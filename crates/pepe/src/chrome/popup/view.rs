//! Чтение всплывающего списка и окошка для кадра, ввода и тестов.

use std::path::Path;

use super::{Modal, Popup, msg::Question};
use crate::chrome::menu::Menu;
use crate::chrome::modal::{View, save_label};
use crate::infra::util::{folder, name};

impl Popup {
    pub(crate) fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    /// Скрытые виды мест в списке мест.
    pub(crate) fn usages_hidden(&self) -> u8 {
        self.usages_hidden
    }

    /// Вид открытого окошка.
    pub(crate) fn modal(&self) -> Option<&Question> {
        self.modal.as_ref().map(|modal| &modal.question)
    }

    /// Окошко для отрисовки: строки-пути - именем и папкой от корня проекта `root`.
    pub(crate) fn modal_view(&self, root: &Path) -> Option<View> {
        let Modal {
            question, focus, ..
        } = self.modal.as_ref()?;
        let checks = (question.rows.iter())
            .map(|(row, on)| match question.paths {
                true => (name(Path::new(row)), folder(Path::new(row), root), *on),
                false => (row.clone(), String::new(), *on),
            })
            .collect();
        let mut buttons = question.buttons.clone();
        if let Some((index, exit)) = question.save
            && let Some((label, _)) = buttons.get_mut(index)
        {
            *label = save_label(exit, &question.rows);
        }

        Some(View {
            width: question.width,
            warning: question.warning,
            title: question.title.clone(),
            close: true,
            name: question.name.clone(),
            text: question.text.clone(),
            checks,
            buttons,
            focus: *focus,
        })
    }

    /// Сдвиг окошка от места посреди.
    pub(crate) fn dialog_shift(&self) -> (f32, f32) {
        self.dialog_shift
    }

    /// Окошко тянут за шапку.
    pub(crate) fn moving(&self) -> bool {
        self.moving.is_some()
    }
}
