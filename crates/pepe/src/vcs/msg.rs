use std::path::PathBuf;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{Reply, view::OpenCause, work::Answer},
    requirements::msg::RequirementAnswer,
    system::{ClipboardRead, GitOutput, PreparedReview, WatchEvent},
};

#[derive(Debug)]
pub enum VcsMsg {
    /// Это окно просмотра: показывает изменения от ревизии `base`; `label` - его название.
    ReviewWindow {
        base: String,
        label: Option<String>,
    },
    /// Показать или скрыть колонку авторов строк.
    Blame,
    /// Открыть строку ссылки на запрос в строке статуса; в окне просмотра - показать список
    /// изменённых файлов в панели.
    OpenReview,
    /// Пришли файлы, изменённые от ревизии просмотра: вывод `git diff --name-status`.
    ChangedFilesListed(Answer<GitOutput>),
    LocalBranches(Answer<LocalBranches>),
    /// Пришли состояния файлов на вопрос с этим номером.
    Statuses(u64, Answer<GitOutput>),
    /// Пришли авторы строк текста `revision`.
    Blamed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
    },
    /// Пришли строки текста `revision`, изменённые от ревизии просмотра.
    Diffed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
    },
    /// F7, Shift+F7: к следующему (1) или прошлому (-1) изменённому месту показанного текста.
    Jump(isize),
    /// Что-то сменилось в каталоге `.git`.
    GitDirChanged(WatchEvent),
    /// `Requirements` ответил, установлена ли программа git.
    RequirementAnswered(Reply<RequirementAnswer>),
    /// Открыть окошко веток по действию `origin`: для перехода (`checkout`) или просмотра.
    OpenBranches {
        origin: OpenCause,
        checkout: bool,
    },
    /// Пришли ветки origin, известные локально.
    KnownRemoteBranches(Answer<GitOutput>),
    /// Пришли ветки origin с сервера.
    RemoteBranches(Answer<GitOutput>),
    /// Проект переключён на ветку `name` либо причина отказа.
    Switched {
        name: String,
        answer: Answer<Result<(), String>>,
    },
    /// Подготовка рабочего каталога просмотра начала шаг с этим номером.
    Step(usize),
    /// Рабочий каталог просмотра готов.
    Prepared(Answer<PreparedReview>),
    /// Окно просмотра закрылось либо не открылось: тогда здесь причина.
    Launched(Answer<Result<(), String>>),
    /// Прочитанное из буфера обмена - окошку с этим номером.
    Pasted(u64, ClipboardRead),
    /// Прочитанное из буфера обмена - строке ссылки с этим номером.
    LinkPasted(u64, ClipboardRead),
    /// Колесо над шапкой или подвалом панели файлов: прокручивает список изменённых файлов.
    Wheel((MouseScrollDelta, TouchPhase)),
}

/// Текущая ветка проекта (пустая строка - её нет), локальные ветки от свежих к старым и каталоги, в
/// которых git хранит их.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalBranches {
    pub current_branch: String,
    pub locals: Vec<String>,
    pub git_dirs: Vec<PathBuf>,
}

impl LocalBranches {
    pub fn has_repo(&self) -> bool {
        !self.git_dirs.is_empty()
    }
}
