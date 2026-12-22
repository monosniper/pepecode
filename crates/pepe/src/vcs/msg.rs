use std::path::PathBuf;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{Reply, view::OpenCause, work::Answer},
    requirements::msg::RequirementAnswer,
    system::{ClipboardRead, GitOutput, PreparedReview, WatchEvent},
};

#[derive(Debug)]
pub enum VcsMsg {
    /// Окно показывает изменения от ревизии `base`; `label` - что просматривается.
    ReviewWindow { base: String, label: Option<String> },
    /// Колонка авторов строк.
    Blame,
    /// Строка ссылки на запрос в строке статуса; в окне просмотра - список изменённых файлов в
    /// панели.
    OpenReview,
    /// Файлы, изменённые от ревизии просмотра: `git diff --name-status`.
    ChangedFilesListed(Answer<GitOutput>),
    /// Текущая ветка, локальные ветки, есть ли каталог `.git`.
    LocalBranches(Answer<LocalBranches>),
    /// Состояния файлов на вопрос с этим номером.
    Statuses(u64, Answer<GitOutput>),
    /// Авторы строк текста `revision`.
    Blamed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
    },
    /// Строки текста `revision`, изменённые от ревизии просмотра.
    Diffed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitOutput>,
    },
    /// F7, Shift+F7: к следующему (1) или прошлому (-1) изменённому месту показанного текста.
    Jump(isize),
    /// Слежка за каталогом `.git`.
    GitDirChanged(WatchEvent),
    /// Ответ `Requirements` о программе git.
    RequirementAnswered(Reply<RequirementAnswer>),
    /// Окошко веток по действию `origin`: для перехода (`checkout`) или просмотра.
    OpenBranches { origin: OpenCause, checkout: bool },
    /// Ветки origin, известные локально.
    KnownRemoteBranches(Answer<GitOutput>),
    /// Ветки origin с сервера.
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
    /// Окно просмотра закрылось; отказ - словами.
    Launched(Answer<Result<(), String>>),
    /// Прочитанное из буфера обмена - окошку с этим номером.
    Pasted(u64, ClipboardRead),
    /// Прочитанное из буфера обмена - строке ссылки с этим номером.
    LinkPasted(u64, ClipboardRead),
    /// Колесо над шапкой или подвалом панели файлов: листает список изменённых, как над ним.
    Wheel((MouseScrollDelta, TouchPhase)),
}

/// Текущая ветка проекта (пустая - её нет), его локальные ветки по свежести и есть ли `.git`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalBranches {
    pub current_branch: String,
    pub locals: Vec<String>,
    pub has_repo: bool,
}
