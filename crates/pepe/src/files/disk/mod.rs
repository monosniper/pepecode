//! Открытые файлы против диска: отметки диска (какими файлы прочитаны и записаны), перемены на
//! диске и сверка с ним (`changes`), вопрос о перемене на диске и перечитывание, очередь записей, меню
//! кодировки и знак вне кодировки (`work`), запись файлов (`save`).

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Encoding, Snapshot};
use pepe_ui::keys::Act;

use crate::app::Fx;
use crate::app::ask::{Asker, Pending};
use crate::chrome::{
    notice::msg::NoticeMsg,
    popup::modal::{self, GO},
    popup::{Popup, msg::PopupMsg},
};
use crate::editor::texts::msg::{Doc, TextsMsg};
use crate::files::disk::changes::{DiskChange, Reply, reply};
use crate::files::disk::msg::DiskMsg;
use crate::guard::msg::GuardMsg;
use crate::paint::Focus;
use crate::text::Phrase;
use crate::viewers::ViewKind;
use pepe_lib::files::disk::save::{Stamp, stamp};
use pepe_lib::popup::{ModalAction, key};

pub(crate) mod changes;
pub(crate) mod encodings;
pub(crate) mod msg;
pub(crate) mod save;
pub(crate) mod view;
mod work;

/// Поток перечитывания в трассе.
const READ_THREAD: &str = "перечитать файл";

/// Задание очереди записей.
#[derive(Debug)]
enum Task {
    /// Снимки текстов и номера их состояния.
    Files(Vec<(Snapshot, u64)>),
    /// Значения в файл настроек; `None` у спрашивающего - он сброшен, ответа нет.
    Settings(PathBuf, Vec<(String, Option<String>)>, Option<Asker<Disk>>),
}

/// Идущая запись: её ответ ждётся.
#[derive(Debug)]
enum Running {
    Files,
    Settings(Option<Asker<Disk>>),
}

/// Что спрошено у `Popup` по билету.
#[derive(Debug)]
enum Popped {
    /// Меню кодировки текста: перечитать или сохранить.
    Encoding(PathBuf),
    /// Кодировки `list` на выбор: текст перечитывается в выбранной (`reread`) или сохраняется.
    Encodings {
        path: PathBuf,
        reread: bool,
        list: Vec<Encoding>,
    },
    /// Знака нет в кодировке текста: сохранить ли в UTF-8.
    Unencodable(PathBuf),
    /// Перечитать текст с правками в кодировке: правки пропадут.
    Reread { path: PathBuf, encoding: Encoding },
}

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
    /// Показанный текст - копия `Shown.path`: вопрос о нём держит клавиши, о нём меню
    /// кодировки.
    shown: Option<PathBuf>,
    /// Открытые тексты - копии `Doc`.
    docs: BTreeMap<PathBuf, Doc>,
    /// Очередь записей: задания ждут конца идущей.
    queue: VecDeque<Task>,
    /// Идущая запись.
    running: Option<Running>,
    /// Меню кодировки, окошки о знаке вне кодировки и о перечитывании: что спрошено по билету.
    popped: Pending<Popped>,
    /// Стенограммы идущих чатов (`DiskMsg::Live` от `Talk`).
    live: HashSet<PathBuf>,
    /// Срок полной сверки после сброса: перемены пачки, на которой он упал, потеряны.
    resync: Option<Instant>,
}

impl Disk {
    /// Размер файла `path` по отметке диска.
    pub(crate) fn bytes(&self, path: &Path) -> Option<u64> {
        self.stamps.get(path).map(|(_, bytes)| *bytes)
    }

    /// Вкладки файла `path` больше нет: отметка диска и неспрошенное о нём забываются.
    fn forget(&mut self, path: &Path) {
        self.asked.remove(path);
        self.stamps.remove(path);
    }

    /// Вопрос о перемене файла `path` на диске снят: текст правится.
    fn forget_disk(&mut self, path: &Path, fx: &mut Fx<Self>) {
        if self.asked.remove(path).is_some() {
            let (path, hold, by) = (path.to_owned(), false, fx.by());
            fx.to(TextsMsg::Hold { path, hold, by });
        }
    }

    /// Файл `path` изменился на диске: `change`; до ответа текст не правится.
    pub(crate) fn disk_changed(&mut self, path: PathBuf, change: DiskChange, fx: &mut Fx<Self>) {
        if self.asked.insert(path.clone(), change).is_none() {
            let by = fx.by();
            fx.to(TextsMsg::Hold {
                path,
                hold: true,
                by,
            });
        }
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

    /// Путь `old` переехал в `new`: отметки файлов под ним - по новому пути, неспрошенное о
    /// них забыто.
    fn moved(&mut self, old: &Path, new: &Path) {
        for path in crate::infra::util::under(self.stamps.keys(), old) {
            let stamp = self.stamps.remove(&path);
            if let (Some(stamp), Some(to)) = (stamp, crate::infra::util::moved(&path, old, new)) {
                self.stamps.insert(to, stamp);
            }
        }
        self.asked.retain(|path, _| !path.starts_with(old));
    }

    /// Файл `path` пишется с `now`: его перемену на диске слежка не принимает за чужую.
    pub(crate) fn writing(&mut self, path: PathBuf, now: Instant) {
        self.writing.insert(path, now);
    }

    /// Файлы, записанные редактором меньше `own` назад к `now`.
    fn own_writes(&mut self, now: Instant, own: Duration) -> HashSet<PathBuf> {
        self.writing
            .retain(|_, &mut at| now.duration_since(at) < own);

        self.writing.keys().cloned().collect()
    }
}

/// Вопрос о перемене файла показанного текста на диске: клавиши и кнопки вопроса,
/// перечитывание файла (в кодировке текста или выбранной) и его итог - текст `Texts`.
impl Disk {
    /// Клавиша `act` при вопросе: стрелки и Tab выбирают кнопку, Enter нажимает её.
    fn question_key(&mut self, act: Act, fx: &mut Fx<Self>) {
        let Some(question) = self.question() else {
            return;
        };
        let focus = Focus::Button(question.focus(self.answer_at));
        match key(focus, Some(act), (0, question.buttons.len(), None)) {
            ModalAction::Moved(Focus::Button(button)) => {
                self.answer_at = Some(button);
                fx.redraw();
            }
            ModalAction::Press(button) => self.answer(button, fx),
            _ => {}
        }
    }

    /// Нажата кнопка `button` вопроса о файле показанного текста.
    fn answer(&mut self, button: usize, fx: &mut Fx<Self>) {
        let Some(path) = self.shown.clone() else {
            return;
        };
        let (Some(&disk), Some(doc)) = (self.asked.get(&path), self.docs.get(&path)) else {
            return;
        };
        self.answer_at = None;
        match reply(disk, doc.dirty, button) {
            Reply::Reload => self.reread(path, None, fx),
            Reply::Overwrite => {
                self.forget_disk(&path, fx);
                // Без отметки диска запись не сверяет файл с прочитанным: пишет поверх.
                self.set_stamp(&path, None);
                fx.to(GuardMsg::Save(Some(vec![path])));
            }
            Reply::Close => fx.to(TextsMsg::Drop(vec![path])),
        }
        fx.redraw();
    }

    /// Выбрано "перечитать текст `path` в кодировке `encoding`": с правками - вопрос.
    fn reread_in(&mut self, path: PathBuf, encoding: Encoding, fx: &mut Fx<Self>) {
        let Some(doc) = self.docs.get(&path) else {
            return;
        };
        if !doc.dirty {
            return self.reread(path, Some(encoding), fx);
        }
        let question = Box::new(modal::reread(&path, encoding));
        let (ticket, asker) = fx.ask::<Popup>();
        self.popped.wait(ticket, Popped::Reread { path, encoding });
        fx.to(PopupMsg::Ask {
            question,
            focus: Focus::Button(GO),
            asker,
        });
    }

    /// Поток перечитывания текста `path` в его кодировке (`wanted` - `None`) или в `wanted`
    /// (байты не в ней - отказ): ответ `Read` с номером текста копии и `force` - правки
    /// пропадают.
    fn reread(&mut self, path: PathBuf, wanted: Option<Encoding>, fx: &mut Fx<Self>) {
        let Some(doc) = self.docs.get(&path) else {
            return;
        };
        let (revision, encoding) = (doc.revision, doc.encoding);
        let lost = DiskMsg::Read {
            path: path.clone(),
            revision,
            read: Err(crate::infra::guard::NOTICE.into()),
            force: true,
        };
        let job = move || {
            let read = match wanted {
                None => ViewKind::read(&path, Some(encoding))
                    .map_err(|error| format!("{}: {error}", path.display())),
                Some(wanted) => read_in(&path, wanted),
            };
            let read = read.map(|buffer| (buffer, stamp(&path)));
            DiskMsg::Read {
                path,
                revision,
                read,
                force: true,
            }
        };
        fx.background(READ_THREAD, job, lost);
    }

    /// Перечитанный файл `path`: текста нет - отброшен; без `force` текст правили после чтения
    /// (номер не `revision`) - отброшен. Иначе отметка новая и вопрос о пути снят; тот же текст -
    /// всё, не текст - сообщение, иначе текст - `Texts`. Отказ - в строку статуса.
    fn read(
        &mut self,
        path: PathBuf,
        revision: u64,
        read: Result<(Buffer, Option<Stamp>), String>,
        force: bool,
        fx: &mut Fx<Self>,
    ) {
        let Some(doc) = self.docs.get(&path) else {
            return log!("перечитанное без текста отброшено: {}", path.display());
        };
        if !force && doc.revision != revision {
            return;
        }
        let (buffer, stamp) = match read {
            Ok(read) => read,
            Err(error) => return fx.to(NoticeMsg::Fail(error)),
        };
        // Тот же текст (`touch`, форматтер без перемен) история отмены и свёртки переживают.
        let same = doc.supported == buffer.is_supported() && buffer.same_as(&doc.snapshot);
        // Отметка меняется вместе с текстом: текст, не принявший новый, при записи предупредит,
        // что файл изменён; не текст - файл не перечитывается на каждое событие диска.
        self.set_stamp(&path, stamp);
        self.forget_disk(&path, fx);
        if same {
            return;
        }
        if !buffer.is_supported() {
            let text = Phrase::NoLongerText(&path.display()).to_string();
            return fx.to(NoticeMsg::Show(text));
        }
        log!("перечитан с диска {}", path.display());
        fx.to(TextsMsg::Reload {
            path,
            revision,
            buffer,
            force,
        });
    }
}

/// Файл `path`, прочитанный в кодировке `encoding`; байты не в ней - отказ.
fn read_in(path: &Path, encoding: Encoding) -> Result<Buffer, String> {
    crate::infra::util::regular(path, crate::infra::util::WHOLE)
        .and_then(|()| Buffer::open_in(path, Some(encoding)))
        .map_err(|error| format!("{}: {error}", path.display()))
        .and_then(|buffer| match buffer.encoding().without_bom() == encoding {
            true => Ok(buffer),
            false => Err(Phrase::NotReadIn {
                path: &path.display(),
                encoding: &encoding.name(),
            }
            .to_string()),
        })
}
