use std::path::PathBuf;

use pepe_lib::{config::settings::Settings, infra::failure::Failure};

#[cfg(test)]
use super::view::Language;
use crate::{
    disk::msg::DiskReply,
    exec::{Reply, work::Answer},
};

#[derive(Debug)]
pub enum ConfigMsg {
    /// Включить или выключить модуль языка мимо файла настроек: короткий путь для сценариев.
    #[cfg(test)]
    ToggleLanguage(Language),
    /// Изменить размер кода на `step` пунктов; `None` - сделать как у интерфейса. Действует сразу,
    /// а потом пишется в файл.
    CodeSize {
        step: Option<i32>,
    },
    Settings(Box<Settings>),
    /// Где файл настроек (`None` - каталога настроек нет), домашний каталог (от него считаются пути
    /// проверок с `~`) и как показывать путь файла на экране настроек.
    SettingsPath {
        file: Option<PathBuf>,
        home: Option<PathBuf>,
        display_path: String,
    },
    /// Записать значения в файл настроек; `None` удаляет строки ключа.
    Store(Vec<(String, Option<String>)>),
    /// Чем кончилась запись значений: новый текст файла или текст отказа.
    Stored(Reply<DiskReply>),
    /// Открыть вкладку файла настроек; если файла нет, она открывается с образцом.
    OpenFile,
    /// Открыть код своей проверки: путь из её команды, от корня проекта или с `~`.
    OpenCheck(String),
    /// Добавить свою проверку: записать её строки в настройки и открыть образец её кода.
    AddCheck,
    /// Файл настроек перечитан после сброса; число - `apply_count`, при котором чтение начато.
    Reread(u64, Answer<Result<String, Failure>>),
    /// Язык интерфейса из применённого текста уже действует.
    LanguageChanged,
}
