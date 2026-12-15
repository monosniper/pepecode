//! Чат с Claude Code (`pepe_lib::chat`): события процесса становятся текстом стенограммы: он
//! дописывается в файл и уходит `Talk` ответами потока чата.

pub(crate) mod chats;
pub(crate) mod msg;
pub(crate) mod view;

use std::{
    collections::{HashMap, VecDeque},
    fs::{self, OpenOptions},
    io::{BufReader, Write},
    path::PathBuf,
    sync::PoisonError,
};

use pepe_lib::chat::{
    Chat, ChatUpdate, Feed, LINE, Process, complaint, prepare, read, spawn, write,
};
use serde_json::Value;

use crate::app::Reply;
use crate::app::ask::Pending;
use crate::chat::msg::TalkMsg;
use crate::text::Phrase;

/// Чаты Claude: работающие и ждущие своей стенограммы, запросы разрешений, строка сообщения.
#[derive(Debug, Default)]
pub(crate) struct Talk {
    /// Чаты по путям стенограмм.
    chats: HashMap<PathBuf, Talking>,
    /// Новые чаты, ждущие открытия своей стенограммы: каталог и первое сообщение.
    waiting: HashMap<PathBuf, (PathBuf, String)>,
    permits: VecDeque<PermissionRequest>,
    /// Вопросы к `Need` (есть ли Claude Code) и к `Prompt`: строка сообщения или список
    /// сохранённых чатов в панели (`true`).
    asked: Pending<bool>,
    /// Первые строки открытых стенограмм с номером текста (копия `Opened`/`Edited`).
    heads: HashMap<PathBuf, (u64, String)>,
    /// Показанный путь (копия `Shown`).
    shown: Option<PathBuf>,
    /// Подпись `Chatting` стоит: хоть один чат занят ходом.
    busy: bool,
}

/// Чат стенограммы: процесс, число ходов, которых он не закончил, и сообщения, ждущие запуска
/// процесса (`None` - процесс запущен).
#[derive(Debug)]
struct Talking {
    chat: Chat,
    turns: usize,
    queued: Option<Vec<String>>,
}

/// Запрос разрешения от чата.
#[derive(Debug)]
struct PermissionRequest {
    /// Стенограмма чата.
    script: PathBuf,
    /// Номер запроса.
    id: String,
    /// Вопрос.
    about: String,
    /// Входные данные вызова.
    input: Value,
}

/// Поток чата стенограммы `script`: готовит запуск команды `command` в каталоге `root` для сессии
/// `session`, запускает процесс (`Launched`) и отдаёт `Talk` его события (`Update`), последним -
/// `Ended`. Чат, закрытый до запуска процесса, процесс сразу завершает.
pub(crate) fn run(
    feed: Feed,
    (command, root, session): (String, PathBuf, String),
    script: PathBuf,
    reply: Reply<Talk>,
) {
    let launch = prepare(&command, &root, &session);
    let started = (launch.as_ref())
        .map_err(Clone::clone)
        .and_then(|launch| spawn(launch, &root, &session));
    let (child, input, output, errors) = match started {
        Ok(started) => started,
        Err(error) => {
            let launch = Err(error);
            return reply.last(TalkMsg::Launched { script, launch });
        }
    };
    {
        let mut process = feed.process.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*process, Process::Closed) {
            crate::infra::process::end(child);
            return reply.end();
        }
        *process = Process::Running(child);
    }
    let script = &script;
    reply.send(TalkMsg::Launched {
        script: script.clone(),
        launch,
    });
    write(input, feed.lines);
    let said = crate::infra::guard::spawn("ошибки чата", move || complaint(errors));
    // Стенограмма на диске - копия для следующих запусков: вкладка получит текст и так. Файл
    // открывается при первой удачной попытке и держится до конца потока.
    let mut file: Option<fs::File> = None;
    let mut tell = |told: ChatUpdate| {
        if let ChatUpdate::Appended(text) = &told {
            if file.is_none() {
                file = OpenOptions::new().append(true).open(script).ok();
            }
            if let Some(file) = &mut file {
                let _ = file.write_all(text.as_bytes());
            }
        }
        reply.send(TalkMsg::Update(script.clone(), told));
    };
    let mut open = false;
    for (line, cut) in crate::infra::util::lines(BufReader::new(output), LINE) {
        if cut {
            let skipped = Phrase::LineSkipped(LINE >> 20);
            tell(ChatUpdate::Appended(format!("[pepe] {skipped}\n")));
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let (text, told) = read(&mut open, &event);
        if !text.is_empty() {
            tell(ChatUpdate::Appended(text));
        }
        told.into_iter().for_each(&mut tell);
    }
    // То, чем claude объясняет отказ запуска: без этого чат завершался бы молча.
    let said = said.join().unwrap_or_default();
    if !said.trim().is_empty() {
        tell(ChatUpdate::Appended(format!("[claude] {}\n", said.trim())));
    }
    reply.last(TalkMsg::Update(script.clone(), ChatUpdate::Ended));
}
