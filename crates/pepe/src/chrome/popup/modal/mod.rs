//! Окошки-вопросы: вид (`Question`) каждого вопроса для службы `Popup`, клавиши окошка и
//! окошко для отрисовки, включая вопрос о файле на диске.

pub(crate) mod drag;

use std::path::{Path, PathBuf};

use crate::chrome::popup::msg::Question;
use crate::paint::{self, Focus, Role};
use crate::text::{Phrase, Text, t};
use pepe_lib::files::file_moves::Transfer;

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
pub(crate) fn rescued(found: &[pepe_lib::session::rescue_files::RescuedFile]) -> Question {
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
}
