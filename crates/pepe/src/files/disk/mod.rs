//! Открытые файлы против диска: отметки диска (какими файлы прочитаны и записаны), поток своей
//! записи, сверка с диском (`changes`), вопросы о переменах на диске, кодировки чтения
//! (`encodings`), запись файлов (`save`).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::app::Fx;
use crate::app::ask::Never;
use crate::editor::texts::msg::TextsMsg;
use crate::files::disk::{
    changes::DiskChange,
    msg::{DiskMsg, Stamp},
};

pub(crate) mod changes;
pub(crate) mod encodings;
pub(crate) mod msg;
pub(crate) mod save;
pub(crate) mod view;

/// Открытые файлы против диска.
#[derive(Debug, Default)]
pub(crate) struct Disk {
    /// Отметки диска об открытых файлах: какими редактор их прочёл или записал.
    stamps: HashMap<PathBuf, Stamp>,
    /// Файлы, которые редактор начал записывать, и когда: их события диска - свои.
    writing: HashMap<PathBuf, Instant>,
    /// Что случилось на диске с файлами вкладок, о чём ещё не спросили.
    asked: HashMap<PathBuf, DiskChange>,
    /// Выбранная кнопка вопроса о файле; `None` - основная.
    answer_at: Option<usize>,
    /// Поток, пишущий файлы.
    writer: Option<JoinHandle<()>>,
    /// Показанный текст - копия `Shown.path`: вопрос о нём держит клавиши.
    shown: Option<PathBuf>,
    /// Стенограммы идущих чатов (`DiskMsg::Live` от `Talk`).
    live: HashSet<PathBuf>,
}

impl Disk {
    /// Размер файла `path` по отметке диска.
    pub(crate) fn bytes(&self, path: &Path) -> Option<u64> {
        self.stamps.get(path).map(|(_, bytes)| *bytes)
    }

    /// Вкладки файла `path` больше нет: отметка диска и неспрошенное о нём забываются.
    pub(crate) fn forget(&mut self, path: &Path) {
        self.asked.remove(path);
        self.stamps.remove(path);
    }

    /// Выбранная кнопка вопроса о файле; `None` - основная.
    pub(crate) fn answer_at(&self) -> Option<usize> {
        self.answer_at
    }

    /// Выбрана кнопка вопроса о перемене на диске.
    pub(crate) fn answer_on(&mut self, button: Option<usize>) {
        self.answer_at = button;
    }

    /// Вопрос о перемене файла `path` на диске снят: текст правится.
    pub(crate) fn forget_disk(&mut self, path: &Path, fx: &mut Fx<Self>) {
        if self.asked.remove(path).is_some() {
            let (path, hold) = (path.to_owned(), false);
            fx.to(TextsMsg::Hold { path, hold });
        }
    }

    /// Файл `path` изменился на диске: `change`; до ответа текст не правится.
    pub(crate) fn disk_changed(&mut self, path: PathBuf, change: DiskChange, fx: &mut Fx<Self>) {
        if self.asked.insert(path.clone(), change).is_none() {
            fx.to(TextsMsg::Hold { path, hold: true });
        }
    }

    /// Перемена файла `path` на диске, о которой ещё не ответили.
    pub(crate) fn disk(&self, path: &Path) -> Option<DiskChange> {
        self.asked.get(path).copied()
    }

    /// Отметка диска файла `path`.
    pub(crate) fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.stamps.get(path).copied()
    }

    /// Отметка диска файла `path` прочитана или записана; `None` - файла нет, забыть.
    pub(crate) fn set_stamp(&mut self, path: &Path, stamp: Option<Stamp>) {
        match stamp {
            Some(stamp) => self.stamps.insert(path.to_owned(), stamp),
            None => self.stamps.remove(path),
        };
    }

    /// Отметка файла `old` переезжает к `new`.
    pub(crate) fn move_stamp(&mut self, old: &Path, new: PathBuf) {
        if let Some(stamp) = self.stamps.remove(old) {
            self.stamps.insert(new, stamp);
        }
    }

    /// Файл `path` пишется с `now`: его перемену на диске слежка не принимает за чужую.
    pub(crate) fn writing(&mut self, path: PathBuf, now: Instant) {
        self.writing.insert(path, now);
    }

    /// Файлы, записанные редактором меньше `own` назад к `now`.
    pub(crate) fn own_writes(&mut self, now: Instant, own: Duration) -> HashSet<PathBuf> {
        self.writing
            .retain(|_, &mut at| now.duration_since(at) < own);

        self.writing.keys().cloned().collect()
    }

    /// Запись файлов идёт в потоке `writer`.
    pub(crate) fn writer(&mut self, writer: JoinHandle<()>) {
        self.writer = Some(writer);
    }

    /// Выход ждёт конца записи.
    pub(crate) fn join_writer(&mut self) {
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

impl crate::app::Component for Disk {
    const PART: crate::app::Part = crate::app::Part::Disk;
    type Msg = DiskMsg;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        match msg {
            DiskMsg::Stamp { path, stamp } => self.set_stamp(&path, stamp),
            DiskMsg::Recheck(path) => {
                // мост: Т5
                fx.legacy("сверка с диском", move |app| {
                    if let Some(index) = app.parts.panes.index_of(&path) {
                        app.recheck(index);
                    }
                });
            }
            DiskMsg::Live { path, live: true } => _ = self.live.insert(path),
            DiskMsg::Live { path, live: false } => _ = self.live.remove(&path),
        }
    }

    /// Отметка диска и неспрошенное о закрытом тексте забыты.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _fx: &mut crate::app::Fx<Self>,
    ) {
        match fact {
            crate::app::Fact::Closed { path, .. } => self.forget(path),
            crate::app::Fact::Shown { path, .. } => self.shown = path.clone(),
            crate::app::Fact::Resynced(state) => {
                self.stamps.retain(|path, _| state.has(path));
                self.asked.retain(|path, _| state.has(path));
            }
            crate::app::Fact::Reset(crate::app::Part::Talk) => self.live.clear(),
            _ => {}
        }
    }

    fn layers(&self) -> crate::app::Layers {
        let asked = (self.shown.as_ref()).is_some_and(|path| self.asked.contains_key(path));
        match asked {
            true => crate::app::Layers::default().with(crate::app::Layer::Question),
            false => crate::app::Layers::default(),
        }
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {}

    /// Вопросы и выбор кнопки забываются (их пути `Texts` снимает на `Reset(Disk)`); отметки и
    /// поток записи остаются.
    fn reset_after_panic(&mut self) {
        self.answer_at = None;
        self.asked.clear();
    }
}
