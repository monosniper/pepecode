//! Окошки-вопросы: вид (`Question`) каждого вопроса для службы `Popup`, клавиши окошка и
//! окошко для отрисовки, включая вопрос о файле на диске.

pub(crate) mod drag;

use std::path::{Path, PathBuf};

use pepe_ui::keys::Act;

use crate::app::ask::Asker;
use crate::chrome::need::Asked;
use crate::chrome::popup::{Popup, msg::Question};
use crate::files::file_moves::Transfer;
use crate::paint::{self, Focus, Role};
use crate::text::{Phrase, Text, t};

/// Кому ответ окошка: спросивший по билету; у окошка старого пути (спросивший ещё без
/// сообщений) - данные вопроса, ответ - мост владельца в `Popup`.
#[derive(Debug)]
pub(crate) enum Ask {
    /// Спросивший сообщением: ответ по билету.
    Asker(Asker<Popup>),
    /// Убрать путь в корзину.
    Trash(PathBuf),
    /// Занятое место переноса или копирования.
    Taken(Transfer),
    /// Перечитать файл с правками в кодировке.
    Reread(PathBuf, pepe_core::Encoding),
    /// Знака нет в кодировке файла: сохранить в UTF-8.
    Unencodable(PathBuf),
    /// Нехватка программы.
    Need(Asked),
    /// Сбросить все сочетания вкладки "Клавиши".
    ResetKeys,
}

/// Кнопки окошка несохранённых правок.
const DISCARD: usize = 0;
const CANCEL: usize = 1;
pub(crate) const SAVE: usize = 2;

/// Кнопки окошек с отменой слева: отмена и действие.
const BACK: usize = 0;
pub(crate) const GO: usize = 1;

/// Кнопка "Сбросить" окошка сброса сочетаний.
pub(crate) const RESET_KEYS: usize = 0;

/// Кнопки окошка правок после сбоя.
pub(crate) const DROP_RESCUED: usize = 0;
pub(crate) const RESTORE: usize = 1;

/// Кнопки окошка занятого места и отмена всего переноса по Esc.
pub(crate) const REPLACE: usize = 0;
pub(crate) const SKIP: usize = 1;
pub(crate) const BOTH: usize = 2;
const ABORT: usize = 3;

/// Окошко с готовыми текстами для отрисовки.
#[derive(Debug)]
pub(crate) struct View {
    pub(crate) width: f32,
    pub(crate) warning: bool,
    pub(crate) title: String,
    pub(crate) close: bool,
    pub(crate) name: String,
    pub(crate) text: String,
    /// Имя, каталог, флажок.
    pub(crate) checks: Vec<(String, String, bool)>,
    pub(crate) buttons: Vec<(String, Role)>,
    pub(crate) focus: Focus,
}

impl View {
    /// Рисует окошко на холсте `canvas` со сдвигом `shift` от места посреди; возвращает сдвиг
    /// после упора в края.
    pub(crate) fn paint(
        &self,
        painter: &mut paint::Painter,
        canvas: &mut paint::Canvas,
        scale: f32,
        shift: (f32, f32),
    ) -> (f32, f32) {
        let checks: Vec<paint::Check> = (self.checks.iter())
            .map(|(name, dir, on)| paint::Check { name, dir, on: *on })
            .collect();
        let buttons: Vec<(&str, Role)> = (self.buttons.iter())
            .map(|(label, role)| (label.as_str(), *role))
            .collect();
        // Подпись под списком, когда клавиши у флажков.
        let note = crate::text::Phrase::RowNotButton {
            enter: &painter.key(pepe_ui::keys::Act::ListAccept),
            tab: &painter.key(pepe_ui::keys::Act::FocusNext),
        }
        .to_string();
        let dialog = paint::Dialog {
            width: self.width,
            warning: self.warning,
            title: &self.title,
            close: self.close,
            name: &self.name,
            text: &self.text,
            checks: &checks,
            note: if matches!(self.focus, Focus::Row(_)) {
                &note
            } else {
                ""
            },
            buttons: &buttons,
            focus: self.focus,
            shift,
        };
        painter.modal(canvas, scale, &dialog)
    }
}

/// Что сделать по клавише в окошке.
#[derive(Debug, PartialEq)]
pub(crate) enum ModalAction {
    Stay,
    /// Выбор сдвинулся.
    Moved(Focus),
    Press(usize),
    Toggle(usize),
}

/// Действие `act` в окошке со строками `rows` и кнопками `buttons`; `cancel` - кнопка Esc.
/// Tab ходит по списку и кнопкам, стрелки - внутри списка или ряда кнопок, Enter нажимает
/// выбранную кнопку, пробел - кнопку или флажок.
pub(crate) fn key(
    focus: Focus,
    act: Option<Act>,
    (rows, buttons, cancel): (usize, usize, Option<usize>),
) -> ModalAction {
    let list = usize::from(rows > 0);
    let stops = buttons + list;
    let stop = match focus {
        Focus::Row(_) => 0,
        Focus::Button(index) => index + list,
    };
    let to_stop = |stop: usize| match stop < list {
        true => Focus::Row(0),
        false => Focus::Button(stop - list),
    };
    if let Focus::Row(row) = focus
        && let Some(row) = crate::editor::keys::pick(act, row, (rows, rows), true, |_| false)
    {
        return ModalAction::Moved(Focus::Row(row));
    }
    let Some(act) = act else {
        return ModalAction::Stay;
    };
    match (act, focus) {
        (Act::CommonCancel, _) => cancel.map_or(ModalAction::Stay, ModalAction::Press),
        (Act::FocusNext | Act::FocusPrev, _) if stops > 0 => {
            let step = if act == Act::FocusPrev { stops - 1 } else { 1 };
            ModalAction::Moved(to_stop((stop + step) % stops))
        }
        (Act::ChoicePrev, Focus::Button(index)) if buttons > 0 => {
            ModalAction::Moved(Focus::Button((index + buttons - 1) % buttons))
        }
        (Act::ChoiceNext, Focus::Button(index)) if buttons > 0 => {
            ModalAction::Moved(Focus::Button((index + 1) % buttons))
        }
        (Act::ButtonPress, Focus::Row(row)) => ModalAction::Toggle(row),
        (Act::ButtonPress | Act::ListAccept, Focus::Button(index)) => ModalAction::Press(index),
        _ => ModalAction::Stay,
    }
}

/// Что выбрано в окошке несохранённых правок.
#[derive(Debug, PartialEq)]
pub(crate) enum Decision {
    Cancel,
    /// Правки всех файлов пропадают.
    Discard,
    /// Записать отмеченные файлы, правки остальных пропадают.
    Save(Vec<PathBuf>, Vec<PathBuf>),
}

pub(crate) fn modal_decision(files: &[(PathBuf, bool)], button: usize) -> Decision {
    let (on, off): (Vec<_>, Vec<_>) = files.iter().partition(|(_, on)| *on);
    let paths =
        |files: Vec<&(PathBuf, bool)>| files.into_iter().map(|(path, _)| path.clone()).collect();
    match button {
        CANCEL => Decision::Cancel,
        SAVE if !on.is_empty() => Decision::Save(paths(on), paths(off)),
        DISCARD | SAVE => Decision::Discard,
        _ => Decision::Cancel,
    }
}

/// Надпись основной кнопки окошка несохранённых правок по флажкам строк-путей `rows`.
pub(crate) fn save_label(exit: bool, rows: &[(String, bool)]) -> String {
    let total = rows.len();
    let on = rows.iter().filter(|(_, on)| *on).count();
    match (on, total - on) {
        (0, _) if exit => t(Text::QuitWithoutSaving).into(),
        (0, _) => t(Text::CloseWithoutSaving).into(),
        (count, 0) => Phrase::SaveAnd { count, exit }.to_string(),
        (count, 1) => {
            let skipped = rows.iter().find(|(_, on)| !on).map(|(path, _)| path);
            let skipped = skipped
                .map(|path| crate::infra::util::name(Path::new(path)))
                .unwrap_or_default();

            Phrase::SaveWithout {
                count,
                skipped: &skipped,
            }
            .to_string()
        }
        (count, _) => Phrase::SaveOf { count, total }.to_string(),
    }
}

/// Окошко без строк с флажками.
fn plain(title: String, name: String, text: &str, buttons: Vec<(String, Role)>) -> Question {
    Question {
        title,
        name,
        text: text.into(),
        rows: Vec::new(),
        paths: false,
        buttons,
        cancel: None,
        width: 480.0,
        warning: false,
        save: None,
    }
}

/// Закрыть окно (`exit`) или тексты `paths` с несохранёнными правками: все отмечены.
pub(crate) fn unsaved(exit: bool, paths: &[PathBuf]) -> Question {
    let title = match exit {
        true => t(Text::SaveBeforeQuit),
        false => t(Text::SaveBeforeClose),
    };
    let buttons = vec![
        (t(Text::DontSave).into(), Role::Danger),
        (t(Text::Cancel).into(), Role::Secondary),
        (String::new(), Role::Primary),
    ];
    let rows = (paths.iter())
        .map(|path| (path.to_string_lossy().into_owned(), true))
        .collect();

    Question {
        rows,
        paths: true,
        cancel: Some(CANCEL),
        width: 560.0,
        save: Some((SAVE, exit)),
        ..plain(
            title.into(),
            String::new(),
            t(Text::UnsavedWillBeLost),
            buttons,
        )
    }
}

/// Убрать `path` в корзину; `dir` - каталог.
pub(crate) fn trash(path: &Path, dir: bool) -> Question {
    let text = match dir {
        true => t(Text::TrashGoesWithContents),
        false => t(Text::TrashGoes),
    };
    let buttons = vec![
        (t(Text::Cancel).into(), Role::Secondary),
        (t(Text::ToTrash).into(), Role::Primary),
    ];
    let name = crate::infra::util::name(path);

    Question {
        cancel: Some(0),
        ..plain(t(Text::TrashQuestion).into(), name, text, buttons)
    }
}

/// Место переноса или копирования `transfer` занято: заменить, пропустить или оставить оба;
/// флажок - ответ для всех занятых. Esc отменяет весь перенос.
pub(crate) fn taken(transfer: &Transfer) -> Question {
    let job = transfer.taken().map(|at| &transfer.jobs[at]);
    let left = transfer.left();
    let text = match transfer.copy {
        true => t(Text::TakenWhereCopied),
        false => t(Text::TakenWhereMoved),
    };
    let name = job.map_or_else(String::new, |job| crate::infra::util::name(&job.to));
    let buttons = vec![
        (t(Text::Replace).into(), Role::Danger),
        (t(Text::Skip).into(), Role::Secondary),
        (t(Text::KeepBoth).into(), Role::Primary),
    ];
    let rows = match left > 1 {
        true => vec![(Phrase::ForAllTaken(left).to_string(), false)],
        false => Vec::new(),
    };

    Question {
        rows,
        cancel: Some(ABORT),
        width: 520.0,
        warning: true,
        ..plain(t(Text::NameTaken).into(), name, text, buttons)
    }
}

/// Перечитать файл `path` с несохранёнными правками в кодировке `encoding`.
pub(crate) fn reread(path: &Path, encoding: pepe_core::Encoding) -> Question {
    let buttons = vec![
        (t(Text::Cancel).into(), Role::Secondary),
        (t(Text::Reread).into(), Role::Primary),
    ];
    let title = Phrase::RereadIn(&encoding.name()).to_string();
    let name = crate::infra::util::name(path);

    Question {
        cancel: Some(BACK),
        warning: true,
        ..plain(title, name, t(Text::RereadLosesEdits), buttons)
    }
}

/// Знака `sign` нет в кодировке `encoding` файла `path`: сохранить в UTF-8 или вернуться к
/// правке.
pub(crate) fn unencodable(path: &Path, sign: char, encoding: pepe_core::Encoding) -> Question {
    let buttons = vec![
        (t(Text::Cancel).into(), Role::Secondary),
        (t(Text::SaveInUtf8).into(), Role::Primary),
    ];
    let encoding = encoding.name();
    let title = Phrase::NotInEncoding {
        sign,
        encoding: &encoding,
    };
    let name = crate::infra::util::name(path);

    Question {
        cancel: Some(BACK),
        width: 520.0,
        warning: true,
        ..plain(title.to_string(), name, t(Text::UnencodableHint), buttons)
    }
}

/// Несохранённые правки `found`, найденные после сбоя: восстановить или отбросить.
pub(crate) fn rescued(found: &[crate::project::rescue_files::RescuedFile]) -> Question {
    let names: Vec<String> = (found.iter())
        .map(|rescued| crate::infra::util::name(&rescued.path))
        .collect();
    let buttons = vec![
        (t(Text::Discard).into(), Role::Danger),
        (t(Text::Restore).into(), Role::Primary),
    ];
    let title = Phrase::RescueFound(found.len()).to_string();

    Question {
        width: 520.0,
        warning: true,
        ..plain(title, names.join(", "), t(Text::RestoreHint), buttons)
    }
}

/// Сбросить все сочетания вкладки "Клавиши"; изменено `count` действий.
pub(crate) fn reset_keys(count: usize) -> Question {
    let buttons = vec![
        (t(Text::ResetStroke).into(), Role::Danger),
        (t(Text::Cancel).into(), Role::Secondary),
    ];
    let (title, name) = (t(Text::ResetAllQuestion), Phrase::ChangedCount(count));

    Question {
        cancel: Some(1),
        width: 380.0,
        ..plain(title.into(), name.to_string(), "", buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(marks: &[bool]) -> Vec<(PathBuf, bool)> {
        let names = ["a.php", "b.php", "sessions.md"];
        (names.iter().zip(marks))
            .map(|(name, on)| (PathBuf::from(name), *on))
            .collect()
    }

    fn rows(marks: &[bool]) -> Vec<(String, bool)> {
        (files(marks).into_iter())
            .map(|(path, on)| (path.to_string_lossy().into_owned(), on))
            .collect()
    }

    #[test]
    fn unsaved_buttons_follow_the_checks() {
        let all = files(&[true, true, true]);
        assert_eq!(modal_decision(&all, CANCEL), Decision::Cancel);
        assert_eq!(modal_decision(&all, DISCARD), Decision::Discard);
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            modal_decision(&all, SAVE),
            Decision::Save(paths(&["a.php", "b.php", "sessions.md"]), vec![])
        );
        let some = files(&[true, false, true]);
        assert_eq!(
            modal_decision(&some, SAVE),
            Decision::Save(paths(&["a.php", "sessions.md"]), paths(&["b.php"]))
        );
        // Без флажков основная кнопка - то же, что "Не сохранять".
        assert_eq!(
            modal_decision(&files(&[false, false]), SAVE),
            Decision::Discard
        );
    }

    #[test]
    fn save_label_tells_what_will_be_saved() {
        assert_eq!(
            save_label(true, &rows(&[true, true, true])),
            "Сохранить 3 и выйти"
        );
        assert_eq!(save_label(false, &rows(&[true])), "Сохранить и закрыть");
        assert_eq!(
            save_label(true, &rows(&[true, true, false])),
            "Сохранить 2, без sessions.md"
        );
        assert_eq!(
            save_label(true, &rows(&[true, false, false])),
            "Сохранить 1 из 3"
        );
        assert_eq!(
            save_label(true, &rows(&[false, false])),
            "Выйти без сохранения"
        );
        assert_eq!(save_label(false, &rows(&[false])), "Закрыть без сохранения");
    }

    #[test]
    fn keys_walk_the_list_and_buttons() {
        let (tab, back) = (Some(Act::FocusNext), Some(Act::FocusPrev));
        let (enter, escape, space) = (
            Some(Act::ListAccept),
            Some(Act::CommonCancel),
            Some(Act::ButtonPress),
        );
        let shape = (3, 3, Some(CANCEL));
        // Enter нажимает выбранную кнопку, Esc - отмену.
        assert_eq!(
            key(Focus::Button(SAVE), enter, shape),
            ModalAction::Press(SAVE)
        );
        assert_eq!(
            key(Focus::Row(1), escape, shape),
            ModalAction::Press(CANCEL)
        );
        // Tab: последняя кнопка - к списку, список - к первой кнопке; Shift+Tab - обратно.
        assert_eq!(
            key(Focus::Button(SAVE), tab, shape),
            ModalAction::Moved(Focus::Row(0))
        );
        assert_eq!(
            key(Focus::Row(2), tab, shape),
            ModalAction::Moved(Focus::Button(0))
        );
        assert_eq!(
            key(Focus::Row(0), back, shape),
            ModalAction::Moved(Focus::Button(SAVE))
        );
        // В списке Enter кнопку не нажимает, пробел переключает флажок.
        assert_eq!(key(Focus::Row(1), enter, shape), ModalAction::Stay);
        assert_eq!(key(Focus::Row(1), space, shape), ModalAction::Toggle(1));
        // Без списка Tab ходит по кнопкам по кругу, без кнопки отмены Esc ничего не делает.
        let shape = (0, 2, None);
        assert_eq!(
            key(Focus::Button(1), tab, shape),
            ModalAction::Moved(Focus::Button(0))
        );
        assert_eq!(key(Focus::Button(1), escape, shape), ModalAction::Stay);
        assert_eq!(
            key(Focus::Button(0), Some(Act::ChoicePrev), shape),
            ModalAction::Moved(Focus::Button(1))
        );
    }
}
