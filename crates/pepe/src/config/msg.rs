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
    /// Текст файла настроек на диске: его записала или перечитала вкладка (до `Fact::Saved` и
    /// `Fact::Edited` - Т4а, Т4б).
    OnDisk(String),
    /// Запись вкладок не идёт: отложенные значения пишутся (до очереди записей `Disk` - Т4а).
    Write,
    /// Ответ своего потока записи с этим номером: новый текст файла или ошибка (до очереди
    /// `Disk` - Т4а).
    Written(u64, Result<String, String>),
    /// Ответ потока чтения после сброса: число применений на его запуске и текст; `None` - не
    /// прочитан.
    Reread(u64, Option<String>),
    /// Окно закрывается: отложенные значения пишутся сразу.
    Flush,
}

impl Message for ConfigMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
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
