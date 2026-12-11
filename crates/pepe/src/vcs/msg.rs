//! Сообщения `Vcs` (git, просмотр ветки) и итоги его фоновых вопросов.

use std::{path::PathBuf, sync::Arc};

use pepe_ui::{blame::Blames, git_status::GitStatuses};

use crate::app::ask::{Message, Ticket};
use crate::search::prompt::msg::{Hit, PromptKind};

/// Сообщение компоненту git.
#[derive(Debug)]
pub(crate) enum VcsMsg {
    /// Строка выбора ветки, перехода на ветку или ссылки на изменения; в окне просмотра ссылка
    /// на изменения - список изменённых файлов.
    Prompt(PromptKind),
    /// Перечитать изменённые от ревизии просмотра файлы; `list` - показать их списком.
    Review { list: bool },
    /// Ctrl+Alt+A: колонка авторов строк.
    ToggleBlame,
    /// F7, Shift+F7: курсор к следующему (1) или предыдущему (-1) изменённому месту показанного.
    JumpToChange(isize),
    /// Старый путь до `Fact::DiskChanged` (Т5) и `Fact::Focused` (Т25а): состояния файлов -
    /// спросить скоро; `heads` - и ветки перечитать.
    Stale { heads: bool },
    /// Итог фонового вопроса git.
    Done(VcsEvent),
    /// Ответ по билету: строка ввода, вопрос о программе git.
    Answered(Ticket, crate::app::Answer),
}

impl Message for VcsMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(VcsMsg::Answered(ticket, answer))
    }
}

/// Итог фонового вопроса git: ветки, просмотр ветки, авторы и изменённые строки.
#[derive(Debug)]
pub(crate) enum VcsEvent {
    /// Ветки origin: известные локально, затем с сервера; `None` - чтение закончено.
    Branches(Option<Vec<String>>),
    /// Текущая ветка проекта, его локальные ветки и есть ли каталог `.git`.
    Heads(String, Vec<String>, bool),
    /// Проект переключён на ветку либо причина отказа.
    Switched(Result<String, String>),
    /// Рабочий каталог с веткой или запросом на слияние готов: его путь и ревизия, от которой
    /// считать изменения, и подпись, либо текст ошибки.
    ReviewReady(Result<(PathBuf, Option<String>, String), String>),
    /// Подготовка просмотра дошла до шага с этим номером.
    ReviewStep(usize),
    /// Файлы, изменённые от ревизии просмотра, и их состояния.
    ReviewFiles(Vec<Hit>, Arc<GitStatuses>),
    /// Состояния файлов рабочего каталога и номер вопроса о них.
    Statuses(u64, Arc<GitStatuses>),
    /// Строки файла, изменённые от ревизии просмотра.
    ReviewChangedLines(PathBuf, Vec<usize>),
    /// Кто менял строки файла, по записи на строку (у файла вне репозитория список пуст), и
    /// номер вопроса.
    BlameReady(PathBuf, u64, Blames),
}
