//! Сообщения `Config` и что сменилось в настройках (`SettingsDiff`).

use crate::app::ask::{Message, Ticket};

/// Сообщение настройкам.
#[derive(Debug)]
pub(crate) enum ConfigMsg {
    /// Значения в файл настроек; `None` удаляет строки ключа.
    Store(Vec<(String, Option<String>)>),
    /// Размер кода на `step` пунктов крупнее или мельче (`None` - как у интерфейса): сразу в
    /// настройках, затем в файле.
    CodeSize { step: Option<i32> },
    /// Вкладка файла настроек; файла нет - с образцом.
    OpenFile,
    /// Вкладка кода своей проверки: путь из её команды (от корня проекта, `~` - дом).
    OpenCheck(String),
    /// Новая своя проверка: её строки в настройках и вкладка образца её кода.
    AddCheck,
    /// Ответ потока чтения после сброса: число применений на его запуске и текст; `None` - не
    /// прочитан.
    Reread(u64, Option<String>),
    /// Ответ очереди записей `Disk`: файл настроек записан.
    Answered(Ticket, crate::app::Answer),
}

impl Message for ConfigMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(ConfigMsg::Answered(ticket, answer))
    }
}

/// Что сменилось против прежних настроек; в повторе после сброса - всё.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SettingsDiff {
    /// Проверки или их область.
    pub(crate) checks: bool,
    pub(crate) inlays: bool,
    pub(crate) languages: bool,
    pub(crate) servers: bool,
    /// Тема или стиль подсветки.
    pub(crate) theme: bool,
    /// Сочетания или ошибки их строк.
    pub(crate) keymap: bool,
    pub(crate) zoom: bool,
    pub(crate) code_zoom: bool,
}
