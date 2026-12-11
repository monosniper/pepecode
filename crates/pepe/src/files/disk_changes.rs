//! Изменения на диске: дерево и вкладки следуют за ними, а вкладке, файл которой изменили
//! или удалили при несохранённых правках, редактор задаёт вопрос окошком.

use crate::files::Files;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use pepe_core::{Buffer, Encoding};

use crate::text::{Text, t};
use crate::viewers::ViewKind;
use crate::{
    files::save::{self, Stamp, stamp},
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

/// Итог сверки файла вкладки с диском.
pub enum DiskCheck {
    Gone,
    /// Изменён: что вышло с новым текстом и отметка диска.
    Changed(ReloadedText, Option<Stamp>),
}

/// Новый текст изменённого файла.
pub enum ReloadedText {
    Text(Buffer),
    /// Не читался: во вкладке были правки.
    Skipped,
    /// Не прочитался: текст ошибки.
    Failed(String),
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
    pub(crate) fn view(self, chosen: Option<usize>) -> crate::chrome::modal::View {
        let focus = Focus::Button(self.focus(chosen));

        crate::chrome::modal::View {
            width: 540.0,
            warning: true,
            title: self.title.into(),
            close: false,
            name: self.name,
            text: self.text,
            checks: Vec::new(),
            buttons: (self.buttons.iter())
                .map(|(label, role)| ((*label).into(), *role))
                .collect(),
            focus,
        }
    }
}

/// Сколько после начала записи файла его события диска считаются своими.
pub(crate) const OWN: Duration = Duration::from_secs(2);

/// Пачка событий диска, разобранная для редактора.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct DiskEventBatch {
    /// Пути без временных файлов записи и копий проверок: их вкладки сверяются с диском.
    pub(crate) tabs: Vec<PathBuf>,
    /// Из них изменённые не своей записью: для поиска, проверок и дерева.
    pub(crate) foreign: Vec<PathBuf>,
    /// Из чужих - те, что появились, пропали или переименованы: их каталоги перечитываются.
    pub(crate) moved: Vec<PathBuf>,
    /// Область изменённых файлов могла смениться: файл появился или пропал, изменился git.
    pub(crate) scope: bool,
}

/// Разбирает пачку событий диска; `own` - путь пишет сам редактор.
pub(crate) fn sort_out(changes: Vec<Change>, own: impl Fn(&Path) -> bool) -> DiskEventBatch {
    let mut sorted = DiskEventBatch::default();
    for Change { path, presence } in changes {
        let transient = path.file_name().is_some_and(|name| {
            save::is_temporary(name)
                || name
                    .as_encoded_bytes()
                    .starts_with(crate::lang::checks::COPY.as_bytes())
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

impl Files {
    /// Подписывается на изменения каталога `dir`.
    pub(crate) fn watch(&mut self, dir: &Path) {
        if let Some(watcher) = &mut self.watcher {
            watcher.watch(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::Event;
    use crate::app::FileEvent;
    use crate::app::ViewEvent;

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
    fn changed_picture_on_disk_is_read_again() {
        let (mut app, events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("redraw");
        let path = dir.join("redraw.png");
        std::fs::write(&path, "не картинка").unwrap();
        crate::app::tests::add_tab(
            &mut app,
            pepe_core::Editor::new(ViewKind::read(&path, None).unwrap()),
        );
        app.recheck(0);
        let rechecked = events.recv_timeout(Duration::from_secs(5)).unwrap();
        let Event::File(FileEvent::Rechecked(checked, state, outcome)) = rechecked else {
            panic!("ждали Rechecked");
        };
        app.rechecked(checked, state, outcome);
        let stamped = events.recv_timeout(Duration::from_secs(5)).unwrap();
        let pictured = events.recv_timeout(Duration::from_secs(5)).unwrap();

        assert!(
            matches!(stamped, Event::File(FileEvent::StampRead(ref at, Some(_))) if *at == path)
        );
        assert!(
            matches!(pictured, Event::View(ViewEvent::PictureDecoded(ref at, Err(_))) if *at == path)
        );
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
