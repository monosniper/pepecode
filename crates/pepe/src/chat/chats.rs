//! `Talk`: сообщение из строки ввода - чату показанной стенограммы или новому чату, стенограмма
//! во вкладке, запросы разрешений, список сохранённых чатов.

use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::Instant,
};

use crate::app::ask::{Never, Ticket};
use crate::app::{Answer, Component, Cx, Fact, Fx, Keep, Layer, Layers, Part};
use crate::chat::msg::TalkMsg;
use crate::chat::{PermissionRequest, Talk, Talking};
use crate::chrome::{
    busy::msg::{BackgroundWork, BusyMsg},
    need::{
        Need,
        msg::{NeedAnswer, NeedMsg},
    },
    notice::msg::NoticeMsg,
};
use crate::editor::texts::msg::{How, TextsMsg};
use crate::files::disk::msg::DiskMsg;
use crate::search::prompt::{
    Prompt,
    msg::{Hit, PromptAnswer, PromptKind, PromptMsg},
};
use crate::text::{Text, t};
use pepe_lib::chat::{self, Chat, ChatUpdate, Launch};
use pepe_lib::platform::needs::Purpose;

impl Talk {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Ctrl+L: есть ли Claude Code - вопрос `Need`; есть или поставлен - строка сообщения.
    fn need(&mut self, fx: &mut Fx<Self>) {
        let (ticket, asker) = fx.ask::<Need>();
        self.asked.wait(ticket, false);
        fx.to(NeedMsg::Lacking {
            programs: vec!["claude"],
            purpose: Purpose::Chat,
            asker,
        });
    }

    /// Строка сообщения Claude.
    fn ask(&mut self, fx: &mut Fx<Self>) {
        let (ticket, asker) = fx.ask::<Prompt>();
        self.asked.wait(ticket, false);
        fx.to(PromptMsg::Ask {
            kind: PromptKind::Chat,
            text: String::new(),
            select: None,
            replace: None,
            close_on_submit: true,
            asker,
        });
    }

    /// Ответ `Need`: Claude Code есть - строка сообщения; ответ строки: Enter - сообщение уходит
    /// чату, закрыта - вопрос снят.
    fn answered(&mut self, ticket: Ticket, answer: Answer, cx: &Cx, fx: &mut Fx<Self>) {
        let answer = match answer {
            Answer::Need(said) => {
                if self.asked.take(ticket).is_some() && !matches!(*said, NeedAnswer::Dropped) {
                    self.ask(fx);
                }
                return;
            }
            Answer::Prompt(answer) if self.asked.get(ticket) == Some(&true) => {
                return self.chat_picked(ticket, *answer, fx);
            }
            Answer::Prompt(answer) => *answer,
            _ => return,
        };
        match answer {
            PromptAnswer::Typing { .. } => _ = self.asked.get(ticket),
            PromptAnswer::Typed { text, .. } => {
                if self.asked.take(ticket).is_some() {
                    self.tell(text, cx, fx);
                }
            }
            PromptAnswer::Dismissed => _ = self.asked.take(ticket),
        }
    }

    /// Сообщение `text` в показанную стенограмму уходит её чату: работающему либо запущенному
    /// заново с той же сессией. Из любой другой вкладки начинается новый чат в каталоге
    /// проекта: его стенограмма создаётся и открывается вкладкой, и только на её `Opened` чат
    /// запускается - всё, что он напишет, дописывается к уже прочитанному тексту.
    fn tell(&mut self, text: String, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(home) = chat::home().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let root = cx
            .root
            .as_deref()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let script = (self.shown.as_ref()).filter(|path| path.starts_with(&home));
        if let Some(script) = script.cloned() {
            let named = (self.heads.get(&script))
                .and_then(|(_, first)| first.trim_end().strip_prefix(chat::TITLE))
                .map(PathBuf::from);
            return self.say(script, named.unwrap_or(root), text, cx, fx);
        }
        let script = match chat::session() {
            Ok(id) => home.join(format!("{id}.md")),
            Err(error) => return fx.to(NoticeMsg::Fail(error)),
        };
        let title = format!("{}{}\n", chat::TITLE, root.display());
        self.waiting.insert(script.clone(), (root, text));
        let how = How {
            template: Some(title),
            ..How::default()
        };
        fx.to(TextsMsg::Open {
            path: script,
            at: None,
            how,
        });
    }

    /// Сообщение `text` чату стенограммы `script`: работающему - сразу, до запуска процесса - в
    /// очередь; чата нет - он запускается командой из настроек в каталоге `root` потоком чата.
    fn say(&mut self, script: PathBuf, root: PathBuf, text: String, cx: &Cx, fx: &mut Fx<Self>) {
        let text = text.trim().to_owned();
        if let Some(talking) = self.chats.get_mut(&script) {
            match &mut talking.queued {
                Some(queued) => queued.push(text),
                None => talking.chat.send_user_message(&text),
            }
            talking.turns += 1;
            return self.update_busy(fx);
        }
        let (chat, feed) = Chat::new();
        let talking = Talking {
            chat,
            turns: 1,
            queued: Some(vec![text]),
        };
        self.chats.insert(script.clone(), talking);
        self.update_busy(fx);
        fx.to(DiskMsg::Live {
            path: script.clone(),
            live: true,
        });
        let session = (script.file_stem().unwrap_or_default())
            .to_string_lossy()
            .into_owned();
        let how = (cx.settings.claude.clone(), root, session);
        let lost = TalkMsg::Update(script.clone(), ChatUpdate::Ended);
        let job = move |reply| crate::chat::run(feed, how, script, reply);
        fx.stream("чат", job, lost, Keep::Detach);
    }

    /// Поток чата `script` запустил процесс: ждавшие сообщения уходят ему; не запустил - чат
    /// остановлен, ошибка - в строку статуса.
    fn launched(&mut self, script: PathBuf, launch: Result<Launch, String>, fx: &mut Fx<Self>) {
        let Some(talking) = self.chats.get_mut(&script) else {
            return;
        };
        if let Err(error) = launch {
            fx.to(NoticeMsg::Fail(error));
            return self.stop(&script, fx);
        }
        log!("чат Claude: {}", script.display());
        for text in talking.queued.take().unwrap_or_default() {
            talking.chat.send_user_message(&text);
        }
    }

    /// Событие чата со стенограммой `script`; чата нет - устаревшее, отброшено.
    fn update(&mut self, script: PathBuf, told: ChatUpdate, fx: &mut Fx<Self>) {
        let Some(talking) = self.chats.get_mut(&script) else {
            return;
        };
        match told {
            ChatUpdate::Appended(text) => fx.to(TextsMsg::Append { path: script, text }),
            // Дерево показанных каталогов следит за диском само; вкладка файла сверяется, даже
            // если её каталог не показан.
            ChatUpdate::FileEdited(path) => fx.to(DiskMsg::Recheck(path)),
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
                talking.turns = talking.turns.saturating_sub(1);
                self.update_busy(fx);
            }
            ChatUpdate::Ended => {
                fx.to(NoticeMsg::Show(t(Text::ChatEnded).into()));
                self.stop(&script, fx);
            }
        }
    }

    /// Чат стенограммы `script` останавливается: процесс завершается, его запросы разрешений
    /// снимаются, стенограмма снова сверяется с диском.
    fn stop(&mut self, script: &Path, fx: &mut Fx<Self>) {
        if self.chats.remove(script).is_none() {
            return;
        }
        self.permits.retain(|permit| permit.script != script);
        fx.to(DiskMsg::Live {
            path: script.to_owned(),
            live: false,
        });
        self.update_busy(fx);
    }

    /// Подпись `Chatting` в строке статуса, пока хоть один чат занят ходом.
    fn update_busy(&mut self, fx: &mut Fx<Self>) {
        let busy = self.chats.values().any(|talking| talking.turns > 0);
        if busy == self.busy {
            return;
        }
        self.busy = busy;
        let (work, by) = (BackgroundWork::Chatting, fx.by());
        match busy {
            true => fx.to(BusyMsg::Begin { work, by }),
            false => fx.to(BusyMsg::End { work, by }),
        }
    }

    /// Ответ на первый в очереди запрос разрешения.
    fn answer_permit(&mut self, allowed: bool) {
        let Some(permit) = self.permits.pop_front() else {
            return;
        };
        log!(
            "разрешение Claude ({}): {}",
            permit.about,
            if allowed { "да" } else { "нет" }
        );
        if let Some(talking) = self.chats.get(&permit.script) {
            talking
                .chat
                .answer(&permit.id, allowed.then_some(permit.input));
        }
    }

    /// Ctrl+Shift+L: сохранённые чаты потоком списка, свежие сверху; без проекта - ничего.
    fn list(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        let (Some(home), Some(_)) = (chat::home(), cx.root.as_ref()) else {
            return;
        };
        let by = fx.by();
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::Searching,
            by,
        });
        fx.background(
            "список чатов",
            move || TalkMsg::Chats(saved(&home)),
            TalkMsg::Chats(Vec::new()),
        );
    }

    /// Список сохранённых чатов прочитан: пусто - так и сказано, иначе список в панели файлов.
    fn chats(&mut self, hits: Vec<Hit>, fx: &mut Fx<Self>) {
        let (work, by) = (BackgroundWork::Searching, fx.by());
        fx.to(BusyMsg::End { work, by });
        if hits.is_empty() {
            return fx.to(NoticeMsg::Show(t(Text::NoSavedChats).into()));
        }
        let (ticket, asker) = fx.ask::<Prompt>();
        self.asked.wait(ticket, true);
        fx.to(PromptMsg::List { hits, asker });
    }

    /// Ответ списка чатов: выбранная стенограмма открыта (`back` - в соседней панели), закрыт -
    /// вопроса нет.
    fn chat_picked(&mut self, ticket: Ticket, answer: PromptAnswer, fx: &mut Fx<Self>) {
        match answer {
            PromptAnswer::Typed { picked, back, .. } => {
                if let Some(path) = picked.as_ref().and_then(Hit::path) {
                    let how = How::jump(true, back);
                    let path = path.to_owned();
                    fx.to(TextsMsg::Open {
                        path,
                        at: None,
                        how,
                    });
                }
            }
            PromptAnswer::Dismissed => _ = self.asked.take(ticket),
            PromptAnswer::Typing { .. } => {}
        }
    }

    /// Копия первой строки стенограммы `doc`; номер не больше хранимого - не применяется.
    fn head(&mut self, doc: &crate::editor::texts::msg::Doc) {
        let script = chat::home().is_some_and(|home| doc.path.starts_with(home));
        let known =
            (self.heads.get(&doc.path)).is_some_and(|(revision, _)| *revision >= doc.revision);
        if !script || known {
            return;
        }
        let first = doc.snapshot.line(0);
        (self.heads).insert(doc.path.clone(), (doc.revision, first));
    }

    /// Путь `old` переехал в `new`: чаты и запросы стенограмм под ним - по новому пути, первые
    /// строки - по разрыву `Edited`.
    fn moved(&mut self, old: &Path, new: &Path) {
        let to = |path: &Path| crate::infra::util::moved(path, old, new);
        self.heads.retain(|path, _| !path.starts_with(old));
        for from in crate::infra::util::under(self.chats.keys(), old) {
            if let (Some(chat), Some(to)) = (self.chats.remove(&from), to(&from)) {
                self.chats.insert(to, chat);
            }
        }
        for from in crate::infra::util::under(self.waiting.keys(), old) {
            if let (Some(wait), Some(to)) = (self.waiting.remove(&from), to(&from)) {
                self.waiting.insert(to, wait);
            }
        }
        for permit in &mut self.permits {
            if let Some(to) = to(&permit.script) {
                permit.script = to;
            }
        }
    }

    /// Текст `path` закрыт или не открылся: его чат останавливается, ждавший не начнётся.
    fn closed(&mut self, path: &Path, fx: &mut Fx<Self>) {
        self.heads.remove(path);
        self.waiting.remove(path);
        self.stop(path, fx);
    }
}

/// Сохранённые чаты каталога `home` строками списка, свежие сверху.
fn saved(home: &Path) -> Vec<Hit> {
    let files = fs::read_dir(home).into_iter().flatten().flatten();
    let mut chats: Vec<_> = files
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    chats.sort_by(|one, other| other.cmp(one));

    (chats.into_iter())
        .filter_map(|(_, path)| Some(Hit::file(first_line(&path)?, path, None)))
        .collect()
}

/// Предел начала стенограммы, где ищется первая реплика, байт.
const HEAD: u64 = 64 << 10;

/// Первая реплика стенограммы `path`: строка `> ` в первых `HEAD` байтах.
fn first_line(path: &Path) -> Option<String> {
    let head = BufReader::new(fs::File::open(path).ok()?.take(HEAD));

    (head.lines().map_while(Result::ok)).find_map(|line| line.strip_prefix("> ").map(str::to_owned))
}

impl Component for Talk {
    const PART: Part = Part::Talk;
    type Msg = TalkMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            TalkMsg::Ask => self.need(fx),
            TalkMsg::Answered(ticket, answer) => self.answered(ticket, answer, cx, fx),
            TalkMsg::Launched { script, launch } => self.launched(script, launch, fx),
            TalkMsg::Update(script, told) => self.update(script, told, fx),
            TalkMsg::Permit(allowed) => {
                self.answer_permit(allowed);
                fx.redraw();
            }
            TalkMsg::List => self.list(cx, fx),
            TalkMsg::Chats(hits) => self.chats(hits, fx),
        }
    }

    /// Копии стенограмм и показанного; ждавший чат запускается на открытии своей стенограммы;
    /// закрытой - останавливается.
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>) {
        match fact {
            Fact::Opened(doc) => {
                self.head(doc);
                if let Some((root, text)) = self.waiting.remove(&doc.path) {
                    self.say(doc.path.clone(), root, text, cx, fx);
                }
            }
            Fact::Edited { doc, .. } => self.head(doc),
            Fact::Closed { path, .. } | Fact::OpenFailed(path) => self.closed(path, fx),
            Fact::Moved(old, new) => self.moved(old, new),
            Fact::Resynced(state) => {
                let gone: Vec<PathBuf> = (self.heads.keys().chain(self.chats.keys()))
                    .filter(|path| !state.has(path))
                    .cloned()
                    .collect();
                for path in gone {
                    self.closed(&path, fx);
                }
                for doc in state.docs.iter() {
                    self.head(doc);
                }
            }
            Fact::Shown { path, .. } => self.shown = path.clone(),
            Fact::Reset(part) => {
                self.asked.forget(*part);
            }
            _ => {}
        }
    }

    /// Есть запрос разрешения - слой `Permit`.
    fn layers(&self) -> Layers {
        match self.permits.is_empty() {
            true => Layers::default(),
            false => Layers::default().with(Layer::Permit),
        }
    }

    fn waits_on(&self, part: Part) -> bool {
        self.asked.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut Cx, _: &mut Fx<Self>) {}

    /// Чаты останавливаются с процессами, ждущие и запросы забываются; копии приходят повтором.
    fn reset_after_panic(&mut self) {
        *self = Talk::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Scene, Step, scenario};
    use crate::chat::view::fake_claude;

    /// Показан `.txt`; команда claude - `claude` (строка настроек), по проверке окружения есть
    /// программы `present`.
    fn plain(claude: String, present: &'static [&'static str]) -> impl Fn(Scene) -> Scene {
        move |s: Scene| {
            let scene = s.project(&[("a.txt", "а")]).open("a.txt");
            scene.settings(&claude).tools(present)
        }
    }

    /// Сообщение из строки: стенограмма нового чата открыта, его поток запущен.
    fn told(h: &mut Harness) -> PathBuf {
        h.send(Part::Keymap, TalkMsg::Ask);
        h.key("A");
        h.key("Enter");
        h.run(Part::Texts, "открытие файла");

        chat::home().unwrap().join("1.md")
    }

    #[test]
    fn reset_after_panic_talk_stops_its_chats() {
        let fall = |h: &mut Harness| {
            let script = told(h);
            assert!(h.view::<Talk>().chatting(&script));
            h.panic_in(Part::Talk, Step::Msg("Update"));
            h.run(Part::Talk, "чат");
            assert!(!h.view::<Talk>().chatting(&script));
        };
        scenario!(C31, scene: plain(fake_claude("Привет"), &["sh"]), steps: fall).copies_agree();
    }

    #[test]
    fn lost_chat_thread_ends_the_chat() {
        let lost = |h: &mut Harness| {
            let script = told(h);
            h.lose(Part::Talk, "чат");
            assert!(!h.view::<Talk>().chatting(&script));
        };
        let trace =
            scenario!(C31, scene: plain(fake_claude("Привет"), &["sh"]), steps: lost).trace();
        assert!(trace.ends_with(
            "- reply(Talk, \"Update\")\n  - to(Talk, Notice, \"Show\")\n  - to(Talk, Disk, \"Live\")\n  - to(Talk, Busy, \"End\")\n"
        ));
    }

    /// Сохранённых чатов нет: так и сказано в строке статуса.
    #[test]
    fn no_saved_chats_are_told() {
        let list = |h: &mut Harness| {
            h.send(Part::Keymap, TalkMsg::List);
            h.run(Part::Talk, "список чатов");
        };
        let trace = scenario!(C31, scene: plain(String::new(), &[]), steps: list).trace();
        assert!(trace.ends_with(
            "- reply(Talk, \"Chats\")\n  - to(Talk, Busy, \"End\")\n  - to(Talk, Notice, \"Show\")\n"
        ));
    }

    /// Программа claude по проверке окружения есть, но не запускается: ошибка потока чата - в
    /// строку статуса, чат остановлен; новый чат ждёт открытия стенограммы.
    #[test]
    fn new_chat_starts_only_after_its_script_is_opened() {
        let failed = |h: &mut Harness| {
            h.send(Part::Keymap, TalkMsg::Ask);
            h.key("A");
            h.key("Enter");
            assert!(h.view::<Talk>().waits());
            h.run(Part::Texts, "открытие файла");
            assert!(!h.view::<Talk>().waits());
            let script = chat::home().unwrap().join("1.md");
            assert!(h.view::<Talk>().chatting(&script));
            h.run(Part::Talk, "чат");
            assert!(!h.view::<Talk>().chatting(&script));
        };
        let claude = "claude = pepe-nonexistent-claude\n".to_owned();
        let scene = plain(claude, &["pepe-nonexistent-claude"]);
        let trace = scenario!(C31, scene: scene, steps: failed).trace();
        assert!(trace.contains("- reply(Talk, \"Launched\")\n  - to(Talk, Notice, \"Fail\")"));
    }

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
}
