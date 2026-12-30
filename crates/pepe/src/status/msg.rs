use std::path::PathBuf;

use pepe_lib::{config::settings::SettingsScope, lang::file_languages::FileRule};

use pepe_ui::draw::parts::StatusSlot;

use crate::exec::{
    ComponentId,
    view::{Rect, WorkId},
};

/// Правило, которое добавили для показанного файла.
#[derive(Clone, Debug, PartialEq)]
pub struct AddedRule {
    pub scope: SettingsScope,
    pub rule: FileRule,
    /// Шаблон правила, под которое файл подходит раньше: действует оно, а не новое.
    pub first_pattern: Option<String>,
}

/// Что показать в строке статуса. Сообщение исчезает при следующей команде тексту или его записи.
#[derive(Debug)]
pub enum StatusMsg {
    /// Правило языка, добавленное из строки статуса, записано.
    RuleAdded(AddedRule),
    Show(String),
    /// Убрать сообщение.
    Clear,
    /// Сообщение об ошибке или отказе.
    Fail(String),
    /// Сообщение, что действие удалось.
    Done(String),
    /// Запомнить файл журнала: его открывает нажатие на сообщение о внутренней ошибке.
    Journal(PathBuf),
}

#[derive(Debug)]
pub enum StatusEvent {
    /// Пользователь просит остановить работу; останавливает её компонент, который её ведёт.
    StopChosen(WorkId),
    /// Нажаты сведения `slot`, которые публикует `component`; `place` - их место в окне.
    PartChosen {
        component: ComponentId,
        slot: StatusSlot,
        place: Rect,
    },
}
