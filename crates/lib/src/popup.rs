//! Всплывающее: клавиши окошка, подпись кнопки сохранения, подписи пунктов меню действий.

use std::path::Path;

use pepe_ui::{
    draw::base::Focus,
    keys::Act,
    text::{Phrase, Text, t},
};

use crate::editor::list::pick;

/// Что сделать по клавише в окошке.
#[derive(Debug, PartialEq)]
pub enum ModalAction {
    Stay,
    /// Выбор сдвинулся.
    Moved(Focus),
    Press(usize),
    Toggle(usize),
}

/// Действие `act` в окошке со строками `rows` и кнопками `buttons`; `cancel` - кнопка Esc.
/// Tab ходит по списку и кнопкам, стрелки - внутри списка или ряда кнопок, Enter нажимает
/// выбранную кнопку, пробел - кнопку или флажок.
pub fn key(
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
        && let Some(row) = pick(act, row, (rows, rows), true, |_| false)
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

/// Надпись основной кнопки окошка несохранённых правок по флажкам строк-путей `rows`.
pub fn save_label(exit: bool, rows: &[(String, bool)]) -> String {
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

/// Подпись пункта меню действия `act` и действие раскладки, клавиша которого при нём; `on` -
/// переключатель включён.
pub fn label(act: Act, on: bool) -> (&'static str, Act) {
    match act {
        Act::ViewWrap if on => (t(Text::NoWrapLines), act),
        Act::ViewWrap => (t(Text::WrapLines), act),
        Act::GitBlame => ("Git Blame", act),
        Act::EditCut => (t(Text::Cut), act),
        Act::EditCopy => (t(Text::Copy), act),
        Act::EditPaste => (t(Text::Paste), act),
        Act::DocsRaw => (t(Text::DocsAsText), act),
        Act::DocsRendered => (t(Text::DocsRendered), act),
        Act::CaretSelectNext => (t(Text::SelectNextOccurrence), act),
        Act::CaretSelectEvery => (t(Text::SelectEveryOccurrence), act),
        Act::CaretSingle => (t(Text::SingleCaret), Act::CommonCancel),
        Act::ListOpenAside => (t(Text::OpenInOtherPane), act),
        Act::TreeNewFile => (t(Text::NewFile), act),
        Act::TreeNewFolder => (t(Text::NewFolder), act),
        Act::TreeRename => (t(Text::Rename), act),
        Act::TreeDelete => (t(Text::Delete), act),
        Act::PathCopy => (t(Text::CopyPath), act),
        Act::PathCopyFromRoot => (t(Text::CopyPathFromRoot), act),
        Act::PathCopyName => (t(Text::CopyName), act),
        _ => (act.name(), act),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Кнопки окошка несохранённых правок.
    const CANCEL: usize = 1;
    const SAVE: usize = 2;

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
