//! Всплывающие окошки и меню: что делает клавиша в окошке, как подписаны кнопка сохранения и пункты
//! меню действий.

use std::path::Path;

use pepe_ui::{
    draw::parts::Focus,
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

use crate::{editor::list::next_selected, files::untitled::is_untitled};

/// Что сделать по клавише в окошке.
#[derive(Debug, PartialEq)]
pub enum ModalAction {
    Stay,
    Moved(Focus),
    Press(usize),
    Toggle(usize),
}

/// Что делает `action` в окошке со строками `rows`, из которых видно `page`, и кнопками `buttons`; `cancel` - номер кнопки,
/// которую нажимает Esc. Tab ходит по списку и кнопкам, стрелки двигают выбор внутри списка или
/// ряда кнопок, Enter нажимает выбранную кнопку, пробел - кнопку или флажок.
pub fn key(
    focus: Focus,
    action: Option<KeyAction>,
    ((rows, page), buttons, cancel): ((usize, usize), usize, Option<usize>),
) -> ModalAction {
    let list_stops = usize::from(rows > 0);
    let stop_count = buttons + list_stops;
    let stop = match focus {
        Focus::Row(_) => 0,
        Focus::Button(index) => index + list_stops,
    };
    let focus_at = |stop: usize| match stop < list_stops {
        true => Focus::Row(0),
        false => Focus::Button(stop - list_stops),
    };
    if let Focus::Row(row) = focus
        && let Some(row) = next_selected(action, row, (rows, page), true, |_| false)
    {
        return ModalAction::Moved(Focus::Row(row));
    }
    let Some(action) = action else {
        return ModalAction::Stay;
    };
    match (action, focus) {
        (KeyAction::CommonCancel, _) => cancel.map_or(ModalAction::Stay, ModalAction::Press),
        (KeyAction::FocusNext | KeyAction::FocusPrev, _) if stop_count > 0 => {
            let step = if action == KeyAction::FocusPrev {
                stop_count - 1
            } else {
                1
            };
            ModalAction::Moved(focus_at((stop + step) % stop_count))
        }
        (KeyAction::ChoicePrev, Focus::Button(index)) if buttons > 0 => {
            ModalAction::Moved(Focus::Button((index + buttons - 1) % buttons))
        }
        (KeyAction::ChoiceNext, Focus::Button(index)) if buttons > 0 => {
            ModalAction::Moved(Focus::Button((index + 1) % buttons))
        }
        (KeyAction::ButtonPress, Focus::Row(row)) => ModalAction::Toggle(row),
        (KeyAction::ButtonPress | KeyAction::ListAccept, Focus::Button(index))
            if index < buttons =>
        {
            ModalAction::Press(index)
        }
        _ => ModalAction::Stay,
    }
}

/// Надпись основной кнопки в окошке несохранённых правок: зависит от того, у каких файлов из `rows`
/// стоит флажок. Безымянному тексту место выбирают в окне системы, а неотмеченный пропадёт, и среди
/// файлов он не считается.
pub fn save_label(exit: bool, rows: &[(String, bool)]) -> String {
    let (untitled, files): (Vec<_>, Vec<_>) =
        (rows.iter()).partition(|(path, _)| is_untitled(Path::new(path)));
    if untitled.iter().any(|(_, is_checked)| *is_checked) {
        return t(if exit {
            UiText::SaveAsAndQuit
        } else {
            UiText::SaveAsDots
        })
        .into();
    }
    let checked_count = files.iter().filter(|(_, is_checked)| *is_checked).count();
    if !untitled.is_empty() && checked_count > 0 && checked_count == files.len() {
        let count = checked_count;

        return Phrase::SaveFilesAnd { count, exit }.to_string();
    }
    let rows = &files;
    let total = rows.len();
    let checked_count = rows.iter().filter(|(_, is_checked)| *is_checked).count();
    match (checked_count, total - checked_count) {
        (0, _) if exit => t(UiText::QuitWithoutSaving).into(),
        (0, _) => t(UiText::CloseWithoutSaving).into(),
        (count, 0) => Phrase::SaveAnd { count, exit }.to_string(),
        (count, 1) => {
            let skipped_path = rows
                .iter()
                .find(|(_, is_checked)| !is_checked)
                .map(|(path, _)| path);
            let skipped_note = skipped_path
                .map(|path| crate::infra::util::name(Path::new(path)))
                .unwrap_or_default();

            Phrase::SaveWithout {
                count,
                skipped_note: shown(skipped_note),
            }
            .to_string()
        }
        (count, _) => Phrase::SaveOf { count, total }.to_string(),
    }
}

/// Сочетание клавиш рядом с пунктом меню для `action`; `get` даёт сочетание действия или пустую
/// строку. Один курсор оставляет и Esc: он подписан, пока у действия нет своего сочетания.
pub fn shortcut_hint<'a>(action: KeyAction, get: impl Fn(KeyAction) -> &'a str) -> &'a str {
    match (action, get(action)) {
        (KeyAction::CaretSingle, "") => get(KeyAction::CommonCancel),
        (_, shortcut) => shortcut,
    }
}

/// Подпись пункта меню для `action` и действие, чьё сочетание клавиш показывается рядом с ней;
/// `is_on` - переключатель включён.
pub fn menu_label(action: KeyAction, is_on: bool) -> (&'static str, KeyAction) {
    match action {
        KeyAction::ViewWrap if is_on => (t(UiText::NoWrapLines), action),
        KeyAction::ViewWrap => (t(UiText::WrapLines), action),
        KeyAction::GitBlame => ("Git Blame", action),
        KeyAction::GitStage if is_on => (t(UiText::UnstageOne), action),
        KeyAction::GitStage => (t(UiText::StageOne), action),
        KeyAction::EditCut => (t(UiText::Cut), action),
        KeyAction::EditCopy => (t(UiText::Copy), action),
        KeyAction::EditPaste => (t(UiText::Paste), action),
        KeyAction::DocsRaw => (t(UiText::DocsAsText), action),
        KeyAction::DocsRendered => (t(UiText::DocsRendered), action),
        KeyAction::CaretSelectNext => (t(UiText::SelectNextOccurrence), action),
        KeyAction::CaretSelectEvery => (t(UiText::SelectEveryOccurrence), action),
        KeyAction::CaretSingle => (t(UiText::SingleCaret), action),
        KeyAction::ListOpenAside => (t(UiText::OpenInOtherPane), action),
        KeyAction::TreeNewFile => (t(UiText::NewFile), action),
        KeyAction::TreeNewFolder => (t(UiText::NewFolder), action),
        KeyAction::TreeRename => (t(UiText::Rename), action),
        KeyAction::TreeDelete => (t(UiText::Delete), action),
        KeyAction::PathCopy => (t(UiText::CopyPath), action),
        KeyAction::PathCopyFromRoot => (t(UiText::CopyPathFromRoot), action),
        KeyAction::PathCopyName => (t(UiText::CopyName), action),
        _ => (action.name(), action),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Кнопки окошка несохранённых правок.
    const CANCEL: usize = 1;
    const SAVE: usize = 2;

    fn files(checked: &[bool]) -> Vec<(PathBuf, bool)> {
        let names = ["a.php", "b.php", "sessions.md"];
        (names.iter().zip(checked))
            .map(|(name, is_checked)| (PathBuf::from(name), *is_checked))
            .collect()
    }

    fn rows(checked: &[bool]) -> Vec<(String, bool)> {
        (files(checked).into_iter())
            .map(|(path, is_checked)| (path.to_string_lossy().into_owned(), is_checked))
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
    fn save_label_asks_for_a_place_while_an_untitled_text_is_checked() {
        let label = |is_exit: bool, is_file_checked: bool, is_untitled_checked: bool| {
            let untitled_path = crate::files::untitled::untitled_path(1);
            let untitled_row = (untitled_path.display().to_string(), is_untitled_checked);

            save_label(
                is_exit,
                &[("/p/a.rs".into(), is_file_checked), untitled_row],
            )
        };
        assert_eq!(label(true, true, true), "Сохранить как… и выйти");
        assert_eq!(label(true, false, true), "Сохранить как… и выйти");
        assert_eq!(label(false, true, true), "Сохранить как…");
        assert_eq!(label(true, true, false), "Сохранить 1 и выйти");
        assert_eq!(label(true, false, false), "Выйти без сохранения");
    }

    #[test]
    fn single_caret_shows_its_own_shortcut_before_escape() {
        let hint = |own_shortcut: &'static str| {
            shortcut_hint(KeyAction::CaretSingle, |action| match action {
                KeyAction::CommonCancel => "Esc",
                _ => own_shortcut,
            })
        };
        assert_eq!(hint(""), "Esc");
        assert_eq!(hint("Alt+1"), "Alt+1");
        assert_eq!(shortcut_hint(KeyAction::EditCut, |_| ""), "");
    }

    #[test]
    fn keys_walk_the_list_and_buttons() {
        let (tab, back_tab) = (Some(KeyAction::FocusNext), Some(KeyAction::FocusPrev));
        let (enter, escape, space) = (
            Some(KeyAction::ListAccept),
            Some(KeyAction::CommonCancel),
            Some(KeyAction::ButtonPress),
        );
        let dialog = ((3, 3), 3, Some(CANCEL));
        // Enter нажимает выбранную кнопку, Esc - кнопку отмены.
        assert_eq!(
            key(Focus::Button(SAVE), enter, dialog),
            ModalAction::Press(SAVE)
        );
        assert_eq!(
            key(Focus::Row(1), escape, dialog),
            ModalAction::Press(CANCEL)
        );
        // Tab идёт с последней кнопки к списку, со списка - к первой кнопке, Shift+Tab - обратно.
        assert_eq!(
            key(Focus::Button(SAVE), tab, dialog),
            ModalAction::Moved(Focus::Row(0))
        );
        assert_eq!(
            key(Focus::Row(2), tab, dialog),
            ModalAction::Moved(Focus::Button(0))
        );
        assert_eq!(
            key(Focus::Row(0), back_tab, dialog),
            ModalAction::Moved(Focus::Button(SAVE))
        );
        // В списке Enter не нажимает кнопку, а пробел переключает флажок.
        assert_eq!(key(Focus::Row(1), enter, dialog), ModalAction::Stay);
        assert_eq!(key(Focus::Row(1), space, dialog), ModalAction::Toggle(1));
        // Без списка Tab ходит по кнопкам по кругу. Без кнопки отмены Esc ничего не делает.
        // Страница списка - сколько строк видно, а не все.
        assert_eq!(
            key(
                Focus::Row(0),
                Some(KeyAction::ListPageDown),
                ((40, 10), 3, None)
            ),
            ModalAction::Moved(Focus::Row(10))
        );
        let dialog = ((0, 1), 2, None);
        assert_eq!(
            key(Focus::Button(1), tab, dialog),
            ModalAction::Moved(Focus::Button(0))
        );
        assert_eq!(key(Focus::Button(1), escape, dialog), ModalAction::Stay);
        assert_eq!(
            key(Focus::Button(0), Some(KeyAction::ChoicePrev), dialog),
            ModalAction::Moved(Focus::Button(1))
        );
    }
}
