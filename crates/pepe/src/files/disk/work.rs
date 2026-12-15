//! Вход `Disk`: очередь записей (тексты - `Write`, файл настроек - `WriteSettings`; по одному
//! заданию, запись вкладки файла настроек и запись значений не затирают одна другую), меню
//! кодировки и окошко о знаке вне кодировки, вопрос о диске и перечитывание (`question`),
//! перемены на диске и сверка (`changes`), копии фактов открытых текстов.

use super::{Disk, Popped, Running, Task};
use crate::app::ask::{Asker, Pending, Ticket};
use crate::app::{Answer, Component, Cx, Fact, Fx, Keep, Layer, Layers, Part, Reply};
use crate::chrome::{
    busy::msg::{BackgroundWork, BusyMsg},
    popup::modal::{self, GO},
    popup::{
        Popup,
        msg::{Anchor, Item, MenuView, PopupAnswer, PopupMsg, RowSign},
    },
};
use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};
use crate::files::disk::{
    changes::DiskChange,
    msg::{DiskAnswer, DiskMsg},
};
use crate::guard::msg::GuardMsg;
use crate::paint::Focus;
use crate::text::{Phrase, Text, t};
use pepe_core::{Command, Encoding, Snapshot};
use pepe_lib::files::disk::save::{self, Job, SaveError};
use std::{path::PathBuf, time::Instant};

/// Поток записи текстов в трассе.
const FILES_THREAD: &str = "запись файлов";
/// Поток записи файла настроек в трассе.
const SETTINGS_THREAD: &str = "запись настроек";
/// Срок полной сверки после сброса в трассе.
const RESYNC_DEADLINE: &str = "сверка";

/// Меню кодировки - над ней в строке статуса, поверх всего окна.
const ENCODING: MenuView = MenuView {
    at: Anchor::Encoding,
    over_window: true,
    tall: false,
    places: None,
    filter: None,
    completing: None,
};

impl Disk {
    /// Задание в очередь; запись не идёт - начинается.
    fn enqueue(&mut self, task: Task, cx: &Cx, fx: &mut Fx<Self>) {
        self.queue.push_back(task);
        self.next(cx, fx);
    }

    /// Следующее задание очереди, если запись не идёт.
    fn next(&mut self, cx: &Cx, fx: &mut Fx<Self>) {
        if self.running.is_some() {
            return;
        }
        if let Some(task) = self.queue.pop_front() {
            match task {
                Task::Files(jobs) => self.write_files(jobs, cx, fx),
                Task::Settings(file, values, asker) => {
                    self.running = Some(Running::Settings(asker));
                    begin(BackgroundWork::SavingSettings, fx);
                    let job = move |reply: Reply<Disk>| {
                        reply.last(DiskMsg::SettingsDone(save::write_settings(&file, &values)));
                    };
                    let lost = DiskMsg::SettingsDone(Err(crate::infra::guard::NOTICE.into()));
                    fx.stream(SETTINGS_THREAD, job, lost, Keep::JoinOnExit);
                }
            }
        }
    }

    /// Поток записи текстов: к каждому снимку - отметка, с которой редактор знает файл; события
    /// диска о файлах задания - свои.
    fn write_files(&mut self, jobs: Vec<(Snapshot, u64)>, cx: &Cx, fx: &mut Fx<Self>) {
        self.running = Some(Running::Files);
        let jobs: Vec<Job> = (jobs.into_iter())
            .map(|(snapshot, state)| Job {
                known: self.stamp(snapshot.path()),
                snapshot,
                state,
            })
            .collect();
        for job in &jobs {
            self.writing(job.snapshot.path().to_owned(), cx.now);
        }
        let lost = (jobs.iter())
            .map(|job| (job.snapshot.path().to_owned(), Err(lost_write())))
            .collect();
        begin(BackgroundWork::Saving, fx);
        let job = move |reply| crate::files::disk::save::write_files(jobs, reply);
        fx.stream(FILES_THREAD, job, DiskMsg::Written(lost), Keep::JoinOnExit);
    }

    /// Ответ потока записи текстов: вопрос о диске снят у записанных, задан у изменённых на
    /// диске; знак вне кодировки - окошко; затем итог `Texts` и `Guard`. Без задания (после
    /// сброса) - отброшен.
    fn written(
        &mut self,
        results: Vec<(PathBuf, Result<u64, SaveError>)>,
        cx: &Cx,
        fx: &mut Fx<Self>,
    ) {
        if !matches!(self.running, Some(Running::Files)) {
            return log!("ответ записи файлов без задания отброшен");
        }
        self.running = None;
        end(BackgroundWork::Saving, fx);
        let (done, asked, failure) = tally(results);
        for (path, refused) in asked {
            match refused {
                SaveError::Unencodable(sign) => self.unencodable(path, sign, fx),
                _ => self.disk_changed(path, DiskChange::Changed, fx),
            }
        }
        for (path, _) in &done {
            log!("записан {}", path.display());
            self.forget_disk(path, fx);
        }
        tell(done, failure, fx);
        self.next(cx, fx);
    }

    /// Ответ потока записи настроек: спросившему, если он не сброшен. Без задания - отброшен.
    fn settings_done(&mut self, result: Result<String, String>, cx: &Cx, fx: &mut Fx<Self>) {
        let Some(Running::Settings(asker)) = self.running.take() else {
            return log!("ответ записи настроек без задания отброшен");
        };
        end(BackgroundWork::SavingSettings, fx);
        if let Some(asker) = asker {
            fx.answer(asker, DiskAnswer::SettingsWritten(result));
        }
        self.next(cx, fx);
    }

    /// Окно закрывается: задания, которые не начались, пишутся здесь же, без ответов; файл,
    /// изменённый на диске вне редактора, не затирается.
    fn flush(&mut self) {
        for task in std::mem::take(&mut self.queue) {
            let failed = match task {
                Task::Files(jobs) => (jobs.into_iter())
                    .map(|(snapshot, state)| Job {
                        known: self.stamp(snapshot.path()),
                        snapshot,
                        state,
                    })
                    .find_map(|job| save::save(&job).err().map(|error| format!("{error:?}"))),
                Task::Settings(file, values, _) => save::write_settings(&file, &values).err(),
            };
            if let Some(error) = failed {
                log!("запись при выходе: {error}");
            }
        }
    }

    /// Сброшен `part`: его записи настроек идут без ответа.
    fn forget_asker(&mut self, part: Part) {
        let forget = |asker: &mut Option<Asker<Disk>>| {
            if asker.as_ref().is_some_and(|asker| asker.is_from(part)) {
                *asker = None;
            }
        };
        if let Some(Running::Settings(asker)) = &mut self.running {
            forget(asker);
        }
        for task in &mut self.queue {
            if let Task::Settings(_, _, asker) = task {
                forget(asker);
            }
        }
        self.popped.forget(part);
    }

    /// Копии открытых текстов по факту `fact`.
    fn copy(&mut self, fact: &Fact) {
        match fact {
            Fact::Opened(doc) | Fact::Edited { doc, .. } => {
                self.docs.insert(doc.path.clone(), doc.clone());
            }
            Fact::Saved { path, clean, .. } => {
                if let Some(doc) = self.docs.get_mut(path) {
                    doc.dirty = !clean;
                }
            }
            Fact::Closed { path, .. } => {
                self.docs.remove(path);
            }
            Fact::Moved(old, _) => self.docs.retain(|path, _| !path.starts_with(old)),
            Fact::Resynced(state) => {
                self.docs = (state.docs.iter())
                    .map(|doc| (doc.path.clone(), doc.clone()))
                    .collect();
            }
            _ => {}
        }
    }
}

impl Disk {
    /// Меню у кодировки показанного текста в строке статуса: перечитать в другой, сохранить в
    /// другой.
    fn encoding_menu(&mut self, fx: &mut Fx<Self>) {
        let Some(path) = self
            .shown
            .clone()
            .filter(|path| self.docs.contains_key(path))
        else {
            return;
        };
        let items = [Text::RereadInEncoding, Text::SaveInEncoding]
            .map(|text| Item::plain(t(text), ""))
            .into();
        self.show(items, Popped::Encoding(path), fx);
    }

    /// Строка меню кодировки: кодировки, в которые текст `path` перечитывается (`reread`) или
    /// сохраняется; нынешняя отмечена (и выбрана).
    fn encodings(&mut self, path: PathBuf, reread: bool, fx: &mut Fx<Self>) {
        let Some(doc) = self.docs.get(&path) else {
            return;
        };
        let (now, list): (Encoding, Vec<Encoding>) = match reread {
            true => (doc.encoding.without_bom(), Encoding::readable().collect()),
            false => (doc.encoding, Encoding::writable().collect()),
        };
        let items = (list.iter())
            .map(|&encoding| Item {
                sign: (encoding == now).then_some(RowSign::Check),
                ..Item::plain(encoding.name(), "")
            })
            .collect();
        self.show(items, Popped::Encodings { path, reread, list }, fx);
    }

    /// Меню со строками `items` над кодировкой; ответ - по билету `popped`.
    fn show(&mut self, items: Vec<Item>, popped: Popped, fx: &mut Fx<Self>) {
        let (ticket, asker) = fx.ask::<Popup>();
        self.popped.wait(ticket, popped);
        fx.to(PopupMsg::Show {
            menu: ENCODING,
            items,
            asker,
        });
    }

    /// Запись текста `path` отказалась: знака `sign` нет в его кодировке - окошко, сохранить ли
    /// в UTF-8.
    fn unencodable(&mut self, path: PathBuf, sign: char, fx: &mut Fx<Self>) {
        let Some(doc) = self.docs.get(&path) else {
            return;
        };
        let question = Box::new(modal::unencodable(&path, sign, doc.encoding));
        let (ticket, asker) = fx.ask::<Popup>();
        self.popped.wait(ticket, Popped::Unencodable(path));
        fx.to(PopupMsg::Ask {
            question,
            focus: Focus::Button(GO),
            asker,
        });
    }

    /// Ответ меню кодировки, окошка о знаке или о перечитывании.
    fn answered(&mut self, ticket: Ticket, answer: Answer, fx: &mut Fx<Self>) {
        let Some(popped) = self.popped.take(ticket) else {
            return;
        };
        let Answer::Popup(answer) = answer else {
            return;
        };
        match (popped, *answer) {
            (Popped::Encoding(path), PopupAnswer::Chosen { item, .. }) => {
                self.encodings(path, item == 0, fx);
            }
            (Popped::Encodings { path, reread, list }, PopupAnswer::Chosen { item, .. }) => {
                match (list.get(item), reread) {
                    (Some(&encoding), true) => self.reread_in(path, encoding, fx),
                    (Some(&encoding), false) => self.save_in(path, encoding, fx),
                    (None, _) => {}
                }
            }
            (Popped::Unencodable(path), PopupAnswer::Pressed { button, .. }) if button == GO => {
                self.save_in(path, Encoding::UTF8, fx);
            }
            (Popped::Reread { path, encoding }, PopupAnswer::Pressed { button, .. })
                if button == GO =>
            {
                self.reread(path, Some(encoding), fx);
            }
            _ => {}
        }
    }

    /// Текст `path` сохраняется в кодировке `encoding`: кодировка - правка текста, затем запись.
    fn save_in(&mut self, path: PathBuf, encoding: Encoding, fx: &mut Fx<Self>) {
        let Some(doc) = self.docs.get(&path) else {
            return;
        };
        fx.to(TextsMsg::Apply {
            on: On::At {
                path: path.clone(),
                revision: doc.revision,
            },
            command: Command::Encode(encoding),
            scroll: ScrollAfter::Stay,
        });
        fx.to(GuardMsg::Save(Some(vec![path])));
    }
}

/// Итог задания записи: сперва `Texts` отмечает записанное, затем `Guard` решает закрытие и
/// отложенную запись.
fn tell(done: Vec<(PathBuf, u64)>, failure: Option<String>, fx: &mut Fx<Disk>) {
    fx.to(TextsMsg::Saved(done));
    fx.to(GuardMsg::Written { failure });
}

fn begin(work: BackgroundWork, fx: &mut Fx<Disk>) {
    let by = fx.by();
    fx.to(BusyMsg::Begin { work, by });
}

fn end(work: BackgroundWork, fx: &mut Fx<Disk>) {
    let by = fx.by();
    fx.to(BusyMsg::End { work, by });
}

/// Отказ записи упавшего потока.
fn lost_write() -> SaveError {
    SaveError::Failed(crate::infra::guard::NOTICE.into())
}

impl Component for Disk {
    const PART: Part = Part::Disk;
    type Msg = DiskMsg;
    type Answer = DiskAnswer;

    fn handle(&mut self, msg: DiskMsg, cx: &mut Cx, fx: &mut Fx<Self>) {
        match msg {
            DiskMsg::Stamp { path, stamp } => self.set_stamp(&path, stamp),
            DiskMsg::Write { jobs } => self.enqueue(Task::Files(jobs), cx, fx),
            DiskMsg::Written(results) => self.written(results, cx, fx),
            DiskMsg::WriteSettings {
                file,
                values,
                asker,
            } => self.enqueue(Task::Settings(file, values, Some(asker)), cx, fx),
            DiskMsg::SettingsDone(result) => self.settings_done(result, cx, fx),
            DiskMsg::Flush => self.flush(),
            DiskMsg::EncodingMenu => self.encoding_menu(fx),
            DiskMsg::QuestionKey(act) => self.question_key(act, fx),
            DiskMsg::Answer(button) => self.answer(button, fx),
            DiskMsg::Read {
                path,
                revision,
                read,
                force,
            } => self.read(path, revision, read, force, fx),
            DiskMsg::Answered(ticket, answer) => self.answered(ticket, answer, fx),
            DiskMsg::Changes { changes, lost } => self.changes(changes, lost, cx, fx),
            DiskMsg::Checked {
                path,
                revision,
                outcome,
            } => self.checked(path, revision, outcome, fx),
            DiskMsg::Recheck(path) => self.check(vec![path], fx),
            DiskMsg::Live { path, live: true } => _ = self.live.insert(path),
            DiskMsg::Live { path, live: false } => _ = self.live.remove(&path),
        }
    }

    /// Копии открытых текстов и показанного; закрытый: отметка диска и неспрошенное забыты;
    /// сброшенный спрашивающий: его запись настроек - без ответа, его меню - забыты; сброшенный
    /// `Talk` - стенограммы его чатов. Фокус окна и смена ветки - сверка всех открытых.
    fn on_fact(&mut self, fact: &Fact, _: &mut Cx, fx: &mut Fx<Self>) {
        self.copy(fact);
        match fact {
            Fact::Focused(true) | Fact::Resync => self.check_all(fx),
            Fact::Closed { path, .. } => self.forget(path),
            Fact::Moved(old, new) => self.moved(old, new),
            Fact::Shown { path, .. } => self.shown = path.clone(),
            Fact::Resynced(state) => {
                self.stamps.retain(|path, _| state.has(path));
                self.asked.retain(|path, _| state.has(path));
            }
            // Стенограммы чатов сброшенного `Talk` снова сверяются с диском.
            Fact::Reset(Part::Talk) => {
                self.forget_asker(Part::Talk);
                self.live.clear();
            }
            Fact::Reset(part) => self.forget_asker(*part),
            _ => {}
        }
    }

    fn layers(&self) -> Layers {
        let asked = (self.shown.as_ref()).is_some_and(|path| self.asked.contains_key(path));
        match asked {
            true => Layers::default().with(Layer::Question),
            false => Layers::default(),
        }
    }

    fn waits_on(&self, part: Part) -> bool {
        self.popped.waits_on(part)
    }

    fn replay(&self, _: &mut Fx<Self>) {}

    /// Полная сверка после сброса.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.resync.map(|at| (at, RESYNC_DEADLINE))
    }

    /// Перемены, на которых `Disk` упал, потеряны: то же, что пачка с потерей событий.
    fn on_deadline(&mut self, _: Instant, cx: &mut Cx, fx: &mut Fx<Self>) {
        if self.resync.take().is_some() {
            self.changes(Vec::new(), true, cx, fx);
        }
    }

    /// Выбор кнопки, меню кодировки и очередь записей забываются (`Guard` больше не ждёт
    /// записи): ответ живого потока записи придёт без задания и будет отброшен. Вопросы о диске,
    /// отметки и копии текстов остаются; пути вопросов `Texts` снимает на `Reset(Disk)` - текст
    /// под вопросом правится. Перемены пачки потеряны - полная сверка по сроку "сейчас".
    fn reset_after_panic(&mut self) {
        self.answer_at = None;
        self.queue.clear();
        self.running = None;
        self.popped = Pending::default();
        self.resync = Some(crate::app::clock());
    }
}

/// Записанные файлы, отказы с вопросом и отказ.
type SaveSummary = (
    Vec<(PathBuf, u64)>,
    Vec<(PathBuf, SaveError)>,
    Option<String>,
);

/// Итоги записи файлов: записанные (файл и состояние редактора, попавшее на диск), отказы
/// с вопросом (файл изменён на диске, знака нет в кодировке) и отказ. Отказ назван по первому
/// файлу; остальные сосчитаны, чтобы повторное сохранение не затёрло их молча.
fn tally(saved: Vec<(PathBuf, Result<u64, SaveError>)>) -> SaveSummary {
    let (mut written, mut asked, mut failures) = (Vec::new(), Vec::new(), Vec::new());
    for (path, result) in saved {
        match result {
            Ok(state) => written.push((path, state)),
            Err(SaveError::Changed) => {
                failures.push(Phrase::ChangedOutside(&path.display()).to_string());
                asked.push((path, SaveError::Changed));
            }
            Err(SaveError::Unencodable(sign)) => {
                failures.push(Phrase::Unencodable(&path.display(), sign).to_string());
                asked.push((path, SaveError::Unencodable(sign)));
            }
            Err(SaveError::Failed(error)) => {
                log!("{error}");
                failures.push(error);
            }
        }
    }
    let failure = match failures.len() {
        0 => None,
        1 => failures.pop(),
        count => Some(
            Phrase::NotWrittenFiles {
                first: &failures[0],
                count,
            }
            .to_string(),
        ),
    };

    (written, asked, failure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::harness::{Harness, Scene, Step, scenario};

    /// Правленый `a.txt` проекта.
    fn edited(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
            .open("a.txt")
            .edited("a.txt", "аа")
    }

    #[test]
    fn reset_after_panic_on_written_forgets_the_queue_and_keeps_the_edits() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Disk, Step::Msg("Written"));
            h.key("Ctrl+S");
            h.run(Part::Disk, FILES_THREAD);
        };
        let h = scenario!(Disk, scene: edited, steps: fall);
        let disk: &Disk = h.view();
        assert!(disk.running.is_none() && disk.queue.is_empty());
        h.copies_agree();
    }

    /// Запись отказала: файл изменён на диске - путь под вопросом (`Hold` у `Texts`); сброс
    /// `Disk` снимает его (обвязка ищет `By` сброшенного в сводке), вопрос остаётся.
    #[test]
    fn reset_after_panic_releases_the_held_text_and_keeps_the_question() {
        let fall = |h: &mut Harness| {
            std::fs::write(h.path("a.txt"), "чужое").expect("файл");
            h.key("Ctrl+S");
            h.run(Part::Disk, FILES_THREAD);
            h.panic_in(Part::Disk, Step::Msg("EncodingMenu"));
            h.send(Part::Mouse, DiskMsg::EncodingMenu);
        };
        let h = scenario!(Disk, scene: edited, steps: fall);
        assert!(h.view::<Disk>().question().is_some());
        h.copies_agree();
    }

    #[test]
    fn lost_write_fails_every_file_and_ends_the_save() {
        let lose = |h: &mut Harness| {
            h.key("Ctrl+S");
            h.lose(Part::Disk, FILES_THREAD);
        };
        let h = scenario!(Disk, scene: edited, steps: lose);
        assert!(h.view::<Disk>().running.is_none());
        let guard = h.view::<crate::guard::Guard>();
        assert_eq!(
            guard.failure().map(String::as_str),
            Some(crate::infra::guard::NOTICE)
        );
        h.copies_agree();
    }

    #[test]
    fn saving_results_name_the_first_failure_and_count_the_rest() {
        let ok = |name: &str, state| (PathBuf::from(name), Ok(state));
        let bad = |name: &str, error: &str| {
            (
                PathBuf::from(name),
                Err(SaveError::Failed(error.to_owned())),
            )
        };
        assert_eq!(
            tally(vec![ok("a", 1), ok("b", 2)]),
            (
                vec![(PathBuf::from("a"), 1), (PathBuf::from("b"), 2)],
                vec![],
                None
            )
        );
        assert_eq!(
            tally(vec![ok("a", 1), bad("b", "нет места")]),
            (
                vec![(PathBuf::from("a"), 1)],
                vec![],
                Some("нет места".into())
            )
        );
        let (written, _, failure) = tally(vec![bad("a", "нет прав"), bad("b", "нет места")]);
        assert!(written.is_empty());
        assert_eq!(failure.as_deref(), Some("нет прав; не записано файлов: 2"));
        // Изменённый на диске файл - отказ и вопрос о нём.
        let changed = (PathBuf::from("c"), Err(SaveError::Changed));
        let (_, asked, failure) = tally(vec![changed]);
        assert_eq!(asked, vec![(PathBuf::from("c"), SaveError::Changed)]);
        assert_eq!(
            failure.as_deref(),
            Some("c изменён на диске вне редактора: не записан")
        );
        // Знака нет в кодировке файла - отказ и вопрос о кодировке.
        let unencodable = (PathBuf::from("d"), Err(SaveError::Unencodable('✓')));
        let (_, asked, failure) = tally(vec![unencodable]);
        assert_eq!(
            asked,
            vec![(PathBuf::from("d"), SaveError::Unencodable('✓'))]
        );
        assert_eq!(
            failure.as_deref(),
            Some("d: знака \"✓\" нет в кодировке файла: не записан")
        );
    }
}
