//! Изменения на диске: дерево и вкладки следуют за ними, а вкладке, файл которой изменили
//! или удалили при несохранённых правках, редактор задаёт вопрос окошком.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_core::Encoding;

use crate::app::{Cx, Fact, Fx, Keep};
use crate::chrome::notice::msg::NoticeMsg;
use crate::files::disk::Disk;
use crate::text::{Phrase, Text, t};
use crate::viewers::ViewKind;
use crate::{
    files::disk::msg::{DiskCheck, DiskEventBatch, DiskMsg, ReloadedText},
    files::disk::save::{self, Stamp, stamp},
    paint::{Focus, Role},
    platform::Change,
};

/// Что случилось на диске с файлом вкладки, пока редактор о нём не спросил.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DiskChange {
    /// Изменён, а во вкладке несохранённые правки.
    Changed,
    Deleted,
}

/// Сверка файла `path` с отметкой `known`: `None` - не изменился или есть, но не читается
/// (остаётся в редакторе как был). Текст читается в кодировке вкладки `encoding`, только если
/// во вкладке нет правок; вид картинки, PDF и архива читает уже окно.
pub(crate) fn check_against_disk(
    path: &Path,
    known: Option<Stamp>,
    (dirty, encoding): (bool, Encoding),
) -> Option<DiskCheck> {
    let now = stamp(path);

    Some(match now {
        // Ошибка, кроме "нет файла" (нет прав на каталог, петля ссылок), - файл есть.
        None if path.try_exists().is_ok_and(|exists| !exists) => DiskCheck::Gone,
        None => return None,
        Some(_) if now == known => return None,
        Some(_) if dirty || !ViewKind::of(path).edits_text() => {
            DiskCheck::Changed(ReloadedText::Skipped, now)
        }
        Some(_) => match ViewKind::read(path, Some(encoding)) {
            Ok(buffer) => DiskCheck::Changed(ReloadedText::Text(buffer), now),
            Err(error) => DiskCheck::Changed(ReloadedText::Failed(error.to_string()), now),
        },
    })
}

/// Что делать с изменённым на диске файлом вкладки.
#[derive(Debug, PartialEq)]
pub(crate) enum Action {
    /// Подставить новый текст.
    Reload,
    /// Спросить: во вкладке правки.
    Ask,
    /// Сверить заново: текст не читался из-за правок, а их уже нет.
    Recheck,
    /// Сказать, что файл не прочитался, и запомнить отметку: без повторных сверок.
    Fail,
}

/// Решение по итогу чтения `read` и тому, есть ли во вкладке правки сейчас.
pub(crate) fn action(read: &ReloadedText, dirty: bool) -> Action {
    match (read, dirty) {
        (_, true) => Action::Ask,
        (ReloadedText::Text(_), false) => Action::Reload,
        (ReloadedText::Skipped, false) => Action::Recheck,
        (ReloadedText::Failed(_), false) => Action::Fail,
    }
}

/// Окошко вопроса о файле: заголовок, пояснение и кнопки.
#[derive(Debug)]
pub(crate) struct Question {
    pub(crate) title: &'static str,
    /// Имя файла вкладки: пояснение идёт после него.
    pub(crate) name: String,
    pub(crate) text: &'static str,
    pub(crate) buttons: &'static [(&'static str, Role)],
}

impl Question {
    /// Кнопка, выбранная клавишами: `chosen` либо основная.
    pub(crate) fn focus(&self, chosen: Option<usize>) -> usize {
        let primary = self
            .buttons
            .iter()
            .position(|(_, role)| *role == Role::Primary);

        chosen.or(primary).unwrap_or(0).min(self.buttons.len() - 1)
    }

    /// Окошко для отрисовки с выбранной кнопкой `chosen`.
    pub(crate) fn view(self, chosen: Option<usize>) -> crate::chrome::popup::modal::View {
        let focus = Focus::Button(self.focus(chosen));

        crate::chrome::popup::modal::View {
            width: 540.0,
            warning: true,
            title: self.title.into(),
            close: false,
            name: self.name,
            text: self.text.into(),
            checks: Vec::new(),
            buttons: (self.buttons.iter())
                .map(|(label, role)| ((*label).into(), *role))
                .collect(),
            focus,
        }
    }
}

/// Поток сверки открытых текстов с диском в трассе.
const CHECK_THREAD: &str = "сверка с диском";

/// Сколько после начала записи файла его события диска считаются своими.
pub(crate) const OWN: Duration = Duration::from_secs(2);

/// Разбирает пачку событий диска; `own` - путь пишет сам редактор.
pub(crate) fn sort_out(changes: Vec<Change>, own: impl Fn(&Path) -> bool) -> DiskEventBatch {
    let mut sorted = DiskEventBatch::default();
    for Change { path, presence } in changes {
        let transient = path.file_name().is_some_and(|name| {
            save::is_temporary(name)
                || name
                    .as_encoded_bytes()
                    .starts_with(crate::lang::diag::msg::COPY.as_bytes())
        });
        if transient {
            continue;
        }
        sorted.tabs.push(path.clone());
        if own(&path) {
            continue;
        }
        let git = path.components().any(|part| part.as_os_str() == ".git");
        sorted.scope |= presence || git;
        if presence {
            sorted.moved.push(path.clone());
        }
        sorted.foreign.push(path);
    }

    sorted
}

/// Вопрос о файле, с которым на диске случилось `disk`; `dirty` - есть несохранённые правки.
pub(crate) fn ask(disk: DiskChange, dirty: bool, name: String) -> Question {
    match (disk, dirty) {
        (DiskChange::Changed, dirty) => Question {
            title: t(Text::FileChangedOnDisk),
            name,
            text: if dirty {
                t(Text::ChangedWithEdits)
            } else {
                t(Text::ChangedNoEdits)
            },
            buttons: const {
                &[
                    (t(Text::WriteMine), Role::Quiet),
                    (t(Text::TakeFromDisk), Role::Primary),
                ]
            },
        },
        (DiskChange::Deleted, true) => Question {
            title: t(Text::FileDeletedFromDisk),
            name,
            text: t(Text::DeletedWithEdits),
            buttons: const {
                &[
                    (t(Text::SaveAgain), Role::Quiet),
                    (t(Text::CloseTab), Role::Primary),
                ]
            },
        },
        (DiskChange::Deleted, false) => Question {
            title: t(Text::FileDeletedFromDisk),
            name,
            text: t(Text::DeletedTabCloses),
            buttons: const { &[(t(Text::CloseTab), Role::Primary)] },
        },
    }
}

/// Что делает кнопка вопроса.
#[derive(Debug, PartialEq)]
pub(crate) enum Reply {
    /// Загрузить с диска: правки стираются.
    Reload,
    /// Записать свой текст поверх изменённого или удалённого файла.
    Overwrite,
    /// Закрыть вкладку удалённого файла: правки стираются.
    Close,
}

/// Кнопка `button` вопроса `ask(disk, dirty)`.
pub(crate) fn reply(disk: DiskChange, dirty: bool, button: usize) -> Reply {
    match (disk, dirty, button) {
        (DiskChange::Changed, _, 0) | (DiskChange::Deleted, true, 0) => Reply::Overwrite,
        (DiskChange::Changed, ..) => Reply::Reload,
        (DiskChange::Deleted, ..) => Reply::Close,
    }
}

/// Перемены на диске (C6): факт `DiskChanged` всем, сверка открытых текстов своим потоком и её
/// итог - текст `Texts` (`Reload`), вопрос о файле (`Hold`) или отметка.
impl Disk {
    /// Пачка событий слежки `changes`; `lost` - часть событий потеряна: факт всем, затем
    /// сверка изменённых открытых путей (при `lost` - всех открытых).
    pub(super) fn changes(&mut self, changes: Vec<Change>, lost: bool, cx: &Cx, fx: &mut Fx<Self>) {
        let writing = self.own_writes(cx.now, OWN);
        let mut batch = sort_out(changes, |path| writing.contains(path));
        batch.scope |= lost;
        let paths: Vec<PathBuf> = match lost {
            true => self.docs.keys().cloned().collect(),
            false => (batch.tabs.iter())
                .filter(|path| self.docs.contains_key(*path))
                .cloned()
                .collect(),
        };
        let all = lost || batch.git();
        let foreign = batch.foreign.clone();
        fx.fact(Fact::DiskChanged(batch, lost));
        // мост: Т7а
        fx.legacy(
            "ответы серверов устарели",
            move |app| {
                app.parts.lsp.stale((!all).then_some(&foreign[..]));
            },
        );
        self.check(paths, fx);
    }

    /// Сверка всех открытых текстов: окно получило фокус, сменилась ветка.
    pub(super) fn check_all(&mut self, fx: &mut Fx<Self>) {
        let paths: Vec<PathBuf> = self.docs.keys().cloned().collect();
        self.check(paths, fx);
    }

    /// Тексты `paths` сверяются с диском одним потоком, каждый со своей отметкой и копией.
    /// Стенограмму идущего чата ведёт чат: она полнее файла. Текст не в UTF-8 не сверяется;
    /// картинка, PDF и архив сверяются.
    pub(super) fn check(&mut self, paths: Vec<PathBuf>, fx: &mut Fx<Self>) {
        let asked: Vec<_> = (paths.into_iter())
            .filter(|path| !self.live.contains(path))
            .filter_map(|path| {
                let doc = self.docs.get(&path)?;
                let checked = doc.supported || !ViewKind::of(&path).edits_text();
                let known = self.stamp(&path);
                let (revision, tab) = (doc.revision, (doc.dirty, doc.encoding));

                checked.then_some((path, known, revision, tab))
            })
            .collect();
        if asked.is_empty() {
            return;
        }
        // Сверка ничего не ждёт: отказ без пути отбрасывается.
        let lost = DiskMsg::Checked {
            path: PathBuf::new(),
            revision: 0,
            outcome: DiskCheck::Gone,
        };
        let job = move |reply: crate::app::Reply<Disk>| {
            for (path, known, revision, tab) in asked {
                if let Some(outcome) = check_against_disk(&path, known, tab) {
                    reply.send(DiskMsg::Checked {
                        path,
                        revision,
                        outcome,
                    });
                }
            }
            reply.end();
        };
        fx.stream(CHECK_THREAD, job, lost, Keep::Detach);
    }

    /// Итог сверки текста `path` с номером `revision`: текста нет - отброшен; файл пропал или
    /// изменён при правках - вопрос; без правок - новый текст; не текст - отметка и факт
    /// `DiskChanged` о нём (вид перечитывает `Viewers`).
    pub(super) fn checked(
        &mut self,
        path: PathBuf,
        revision: u64,
        outcome: DiskCheck,
        fx: &mut Fx<Self>,
    ) {
        let Some(dirty) = self.docs.get(&path).map(|doc| doc.dirty) else {
            return;
        };
        fx.redraw();
        let (read, stamp) = match outcome {
            DiskCheck::Gone => return self.disk_changed(path, DiskChange::Deleted, fx),
            // Вид не текста изменился без события слежки: перемена - фактом, вид перечитывает
            // `Viewers`.
            DiskCheck::Changed(_, stamp) if !ViewKind::of(&path).edits_text() => {
                self.set_stamp(&path, stamp);
                let tabs = vec![path];
                let batch = DiskEventBatch {
                    tabs,
                    ..Default::default()
                };
                return fx.fact(Fact::DiskChanged(batch, false));
            }
            DiskCheck::Changed(read, stamp) => (read, stamp),
        };
        match (action(&read, dirty), read) {
            (Action::Reload, ReloadedText::Text(buffer)) => {
                self.read(path, revision, Ok((buffer, stamp)), false, fx);
            }
            (Action::Ask, _) => self.disk_changed(path, DiskChange::Changed, fx),
            (Action::Recheck, _) => self.check(vec![path], fx),
            (Action::Fail, ReloadedText::Failed(error)) => {
                // Отметка запомнена: следующая сверка не прочитает файл снова, пока он не
                // изменится.
                if let Some(stamp) = stamp {
                    self.set_stamp(&path, Some(stamp));
                }
                let error = Phrase::NotRead {
                    path: &path.display(),
                    error: &error,
                };
                fx.to(NoticeMsg::Fail(error.to_string()));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn unreadable_file_is_not_gone() {
        let directory = crate::infra::util::TempDir::new("locked");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let known = stamp(&path);
        crate::platform::set_mode(&directory, 0o000).unwrap();
        // Суперпользователь читает и закрытый каталог: тогда проверять нечего.
        let locked = fs::metadata(&path).is_err();
        let unreadable = check_against_disk(&path, known, (false, Encoding::UTF8));
        crate::platform::set_mode(&directory, 0o755).unwrap();
        fs::remove_file(&path).unwrap();
        let gone = check_against_disk(&path, known, (false, Encoding::UTF8));

        assert!(!locked || unreadable.is_none());
        assert!(matches!(gone, Some(DiskCheck::Gone)));
    }

    #[test]
    fn disk_events_are_sorted_by_who_changed_what() {
        let change = |path: &str, presence| Change {
            path: PathBuf::from(path),
            presence,
        };
        let own = |path: &Path| path == Path::new("/p/saved.php");
        let paths = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        // Своя запись: временный файл, переименованный поверх файла.
        let saved = sort_out(
            vec![
                change("/p/.saved.php.7.pepe-save", true),
                change("/p/saved.php", true),
            ],
            own,
        );
        assert_eq!(
            saved,
            DiskEventBatch {
                tabs: paths(&["/p/saved.php"]),
                ..DiskEventBatch::default()
            }
        );
        // Копия для проверки пропускается, чужая правка - без смены области.
        let edited = sort_out(
            vec![
                change("/p/.pepe-check-1-a.php", true),
                change("/p/a.php", false),
            ],
            own,
        );
        assert_eq!(edited.foreign, paths(&["/p/a.php"]));
        assert!(!edited.scope && edited.moved.is_empty());
        // Новый файл и удаление меняют область и каталог; индекс git - область.
        let created = sort_out(vec![change("/p/new.php", true)], own);
        assert_eq!(
            (created.moved, created.scope),
            (paths(&["/p/new.php"]), true)
        );
        let committed = sort_out(vec![change("/p/.git/index", false)], own);
        assert!(committed.scope && committed.moved.is_empty());
    }

    #[test]
    fn every_button_of_a_disk_question_does_what_it_says() {
        let cases = [
            (
                DiskChange::Changed,
                false,
                [Reply::Overwrite, Reply::Reload].as_slice(),
            ),
            (
                DiskChange::Changed,
                true,
                &[Reply::Overwrite, Reply::Reload],
            ),
            (DiskChange::Deleted, true, &[Reply::Overwrite, Reply::Close]),
            (DiskChange::Deleted, false, &[Reply::Close]),
        ];
        for (disk, dirty, replies) in cases {
            let Question { text, buttons, .. } = ask(disk, dirty, "a.php".into());
            assert_eq!(text.contains("несохранённые правки"), dirty);
            assert_eq!(buttons.len(), replies.len());
            for (button, expected) in replies.iter().enumerate() {
                assert_eq!(
                    &reply(disk, dirty, button),
                    expected,
                    "{:?}",
                    buttons[button]
                );
            }
            // Основная кнопка выбрана сразу и стоит последней.
            let question = ask(disk, dirty, "a.php".into());
            assert_eq!(question.focus(None), replies.len() - 1);
            assert_eq!(question.focus(Some(0)), 0);
        }
    }

    #[test]
    fn changed_file_is_reloaded_asked_rechecked_or_reported_once() {
        let failed = ReloadedText::Failed("нет доступа".into());
        assert_eq!(action(&failed, false), Action::Fail);
        assert_eq!(action(&failed, true), Action::Ask);
        assert_eq!(action(&ReloadedText::Skipped, false), Action::Recheck);
        assert_eq!(action(&ReloadedText::Skipped, true), Action::Ask);
    }
}
