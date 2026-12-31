use std::path::PathBuf;

use pepe_lib::{
    config::settings::SettingsScope, infra::failure::Failure, lang::file_languages::RuleEdit,
};
use pepe_ui::draw::CodeFontInfo;

use crate::{
    exec::{Reply, view::Rect, work::Answer},
    popup::msg::PopupAnswer,
    system::{ClipboardRead, GithubStatus, GitlabStatus, InstallResult},
};

#[derive(Debug)]
pub enum SettingsScreenMsg {
    /// Открыть или закрыть экран по Ctrl+, ; с `connections` (Ctrl+Shift+,) он открывается на
    /// разделе "Подключения".
    Toggle { connections: bool },
    /// Открыть форматирование модуля языка с этим номером.
    ShowFormat(usize),
    /// Открыть правила "шаблон пути → язык" проекта или общие.
    ShowFileRules(SettingsScope),
    /// Браузер открыл ссылку или не смог.
    LinkOpened(Answer<Result<(), Failure>>),
    /// Узел GitLab из адреса удалённого этого проекта.
    RemoteRead(Option<PathBuf>, Answer<Option<String>>),
    /// Подключение к этому узлу GitLab проверено.
    GitlabChecked(String, Answer<GitlabCheck>),
    /// Подключение к GitHub проверено.
    GithubChecked(Answer<GithubCheck>),
    /// Токен записан в связку ключей или не записался.
    TokenSaved(u64, Answer<Result<(), Failure>>),
    /// Токен этого узла убран из связки ключей или остался в ней.
    TokenForgotten((String, u64), Answer<Result<(), Failure>>),
    /// Установка программы связки ключей закончилась.
    KeyringInstalled(Answer<InstallResult>),
    /// Моноширинные шрифты системы с этим номером набора (`Fonts::system_version`).
    CodeFontsFound(u32, Answer<Vec<CodeFontInfo>>),
    /// Содержимое буфера обмена для вставки в поле.
    Pasted(PasteField, ClipboardRead),
    /// Открыть список языков файла: его название языка в строке состояния стоит на этом месте.
    ChooseFileLanguage(PathBuf, Rect),
    /// Правку правил языков не приняли; почему, уже сказано.
    RulesRefused(SettingsScope, RuleEdit),
    /// Текст из буфера обмена для поля списка языков, открытого у этого файла.
    FileLanguagePasted(PathBuf, ClipboardRead),
    /// Ответ окошка "Сбросить все сочетания?".
    ResetAnswered(Reply<PopupAnswer>),
}

/// Проверка узла GitLab и час с минутой, когда она закончилась.
#[derive(Clone, Debug)]
pub struct GitlabCheck {
    pub status: GitlabStatus,
    pub time: Option<(u8, u8)>,
}

/// Проверка GitHub и час с минутой, когда она закончилась.
#[derive(Clone, Debug)]
pub struct GithubCheck {
    pub status: GithubStatus,
    pub time: Option<(u8, u8)>,
}

/// Поле экрана настроек, в которое вставляют из буфера обмена.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PasteField {
    /// Адрес узла GitLab.
    Gitlab,
    KeySearch,
    FontSearch,
    /// Шаблон пути в правиле языка.
    RulePattern,
    /// Поиск в списке языков правила.
    LanguageSearch,
}
