use std::path::PathBuf;

use pepe_lib::config::settings::Settings;

use super::view::Language;
use crate::exec::{Reply, work::Answer};

#[derive(Debug)]
pub enum ConfigMsg {
    /// Включить или выключить модуль языка.
    ToggleLanguage(Language),
    /// Размер кода: на столько пунктов, `None` - как у интерфейса; сразу в настройках, затем в
    /// файле.
    CodeSize { step: Option<i32> },
    /// Прочитанные настройки.
    Settings(Box<Settings>),
    /// Файл настроек (`None` - каталога настроек нет), дом (от него пути проверок с `~`) и как
    /// путь файла показан на экране настроек.
    SettingsPath {
        file: Option<PathBuf>,
        home: Option<PathBuf>,
        shown: String,
    },
    /// Значения в файл настроек; `None` удаляет строки ключа.
    Store(Vec<(String, Option<String>)>),
    /// Ответ записи значений: новый текст файла или отказ словами.
    Stored(Reply<Result<String, String>>),
    /// Вкладка файла настроек; файла нет - с образцом.
    OpenFile,
    /// Вкладка кода своей проверки: путь из её команды (от корня проекта, `~` - дом).
    OpenCheck(String),
    /// Новая своя проверка: её строки в настройках и вкладка образца её кода.
    AddCheck,
    /// Файл настроек перечитан после сброса: число применений на его запуске и текст.
    Reread(u64, Answer<Option<String>>),
}
