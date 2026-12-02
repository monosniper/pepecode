//! Чаты с Claude Code: сообщения из строки ввода, стенограмма во вкладке, запросы разрешений.

use std::{fs, path::Path, thread};

use winit::keyboard::{Key, NamedKey};

use super::{App, CHATTING, Event, Hit, SEARCHING};
use crate::chat::{self, Chat, Told};

impl App {
    /// Enter в строке сообщения. В показанную стенограмму сообщение уходит её чату: работающему
    /// либо продолженному с той же сессии. Из любой другой вкладки начинается новый чат
    /// в каталоге проекта; его стенограмма открывается вкладкой.
    pub(super) fn tell(&mut self) {
        let text = self
            .prompt
            .take()
            .map(|prompt| prompt.text)
            .unwrap_or_default();
        self.redraw();
        let Some(home) = chat::home().filter(|_| !text.trim().is_empty()) else {
            return;
        };
        let shown = self.tabs.get(self.active).map(|editor| editor.buffer());
        let (script, root, resume) = match shown.filter(|buffer| buffer.path().starts_with(&home)) {
            Some(buffer) => {
                let first = buffer.line(0, 0..buffer.line_len(0));
                let root = first.trim_end().strip_prefix(chat::TITLE).map(Into::into);

                (
                    buffer.path().to_owned(),
                    root.unwrap_or_else(|| self.tree.root().to_owned()),
                    true,
                )
            }
            None => match chat::session() {
                Ok(id) => (
                    home.join(format!("{id}.md")),
                    self.tree.root().to_owned(),
                    false,
                ),
                Err(error) => return self.say(error),
            },
        };
        if !self.chats.contains_key(&script) {
            let session = script.file_stem().unwrap_or_default().to_string_lossy();
            let session = (session.as_ref(), resume);
            match Chat::start(
                &self.claude,
                &root,
                script.clone(),
                session,
                self.proxy.clone(),
            ) {
                Ok(chat) => self.chats.insert(script.clone(), (chat, false)),
                Err(error) => return self.say(error),
            };
            log!("чат Claude в {}: {}", root.display(), script.display());
            self.load(
                script.clone(),
                Some(format!("{}{}\n", chat::TITLE, root.display())),
            );
        }
        if let Some((chat, working)) = self.chats.get_mut(&script) {
            chat.say(text.trim());
            *working = true;
        }
        self.toil();
    }

    /// Событие чата со стенограммой `script`.
    pub(super) fn chatted(&mut self, script: &Path, told: Told) {
        match told {
            Told::Wrote => {
                if let Some(index) = self.tab_of(script) {
                    self.recheck(index, true);
                }
            }
            // Правка Claude попадает в открытые вкладки и дерево тем же путём, что и любая
            // сделанная вне редактора.
            Told::Touched => self.sync(),
            Told::Asks(id, about, input) => {
                self.permits
                    .push_back((script.to_owned(), id, about, input));
                self.redraw();
            }
            Told::Done => {
                if let Some((_, working)) = self.chats.get_mut(script) {
                    *working = false;
                }
                self.toil();
            }
            Told::Ended => {
                if self.hang_up(script) {
                    self.say(
                        "чат Claude завершился: следующее сообщение в его вкладке продолжит его"
                            .into(),
                    );
                }
            }
        }
    }

    /// Клавиша при запросе разрешения: Enter разрешает вызов, Escape запрещает, остальные ждут.
    pub(super) fn permit(&mut self, key: &Key) {
        let allowed = match key {
            Key::Named(NamedKey::Enter) => true,
            Key::Named(NamedKey::Escape) => false,
            _ => return,
        };
        if let Some((script, id, about, input)) = self.permits.pop_front() {
            log!(
                "разрешение Claude ({about}): {}",
                if allowed { "да" } else { "нет" }
            );
            if let Some((chat, _)) = self.chats.get(&script) {
                chat.answer(&id, allowed.then_some(input));
            }
        }
        self.redraw();
    }

    /// Останавливает чат со стенограммой `script`; `false` - такого чата не было.
    pub(super) fn hang_up(&mut self, script: &Path) -> bool {
        let chat = self.chats.remove(script);
        self.permits.retain(|(asking, ..)| asking != script);
        self.toil();

        chat.is_some()
    }

    /// Подпись в строке статуса, пока хоть один чат занят ходом.
    fn toil(&mut self) {
        self.busy.retain(|&work| work != CHATTING);
        if self.chats.values().any(|(_, working)| *working) {
            self.busy.push(CHATTING);
        }
        self.redraw();
    }

    /// Ctrl+Shift+L: сохранённые чаты списком в панели файлов, свежие сверху.
    pub(super) fn saved(&mut self) {
        let Some(home) = chat::home() else {
            return;
        };
        self.grepped += 1;
        let (id, proxy) = (self.grepped, self.proxy.clone());
        self.begin(SEARCHING);
        thread::spawn(move || {
            let files = fs::read_dir(&home).into_iter().flatten().flatten();
            let mut chats: Vec<_> = files
                .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
                .collect();
            chats.sort_by(|one, other| other.cmp(one));
            // ponytail: каждая стенограмма читается целиком ради первой реплики; читать начало
            // файла, если чатов станут тысячи.
            let hits = chats.into_iter().filter_map(|(_, path)| {
                let text = fs::read_to_string(&path).ok()?;
                let label = text
                    .lines()
                    .find_map(|line| line.strip_prefix("> "))?
                    .to_owned();

                Some(Hit {
                    path,
                    place: None,
                    label,
                })
            });
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Hits(id, hits.collect()));
        });
    }
}
