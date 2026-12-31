use std::path::PathBuf;

use pepe_lib::{
    config::settings::{Settings, SettingsScope},
    infra::failure::Failure,
    lang::file_languages::{AssignedLanguage, FileRule, RuleEdit},
};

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
    /// Чем кончилась запись значений в файл настроек `file`: новый его текст или текст отказа.
    Stored {
        scope: SettingsScope,
        file: PathBuf,
        reply: Reply<DiskReply>,
    },
    /// Изменить список правил "шаблон пути → язык" и записать его. Действует сразу.
    EditFileRules(SettingsScope, RuleEdit),
    /// Добавить правило, выбранное для файла `path`, и сообщить об этом, когда оно записано. Язык,
    /// выбранный только для этого файла, забывается.
    AddRuleForFile {
        scope: SettingsScope,
        rule: FileRule,
        path: PathBuf,
    },
    /// Язык одного открытого файла, пока его не закроют.
    ChooseLanguage(PathBuf, AssignedLanguage),
    /// Открыть вкладку файла настроек; если файла нет, она открывается с образцом.
    OpenFile,
    /// Открыть вкладку файла настроек проекта. Пока он не появился, говорит об этом.
    OpenProjectFile,
    /// Открыть код своей проверки: путь из её команды, от корня проекта или с `~`.
    OpenCheck(String),
    /// Добавить свою проверку: записать её строки в настройки и открыть образец её кода.
    AddCheck,
    /// Файл настроек прочитан: сменился проект или сам файл, `Config` сброшен. Число -
    /// `apply_count`, при котором чтение начато; `None` вместо текста - файла нет, и настройки
    /// остаются прежними.
    Reread(SettingsScope, u64, Answer<Result<Option<String>, Failure>>),
    /// Язык интерфейса из применённого текста уже действует.
    LanguageChanged,
}
