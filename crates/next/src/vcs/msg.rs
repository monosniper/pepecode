use std::path::PathBuf;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{Reply, view::Origin, work::Answer},
    need::msg::Answer as Needed,
    world::{GitSaid, Pasted, Prepared, Watched},
};

#[derive(Debug)]
pub enum VcsMsg {
    /// Окно показывает изменения от ревизии `base`; `label` - что просматривается.
    Review { base: String, label: Option<String> },
    /// Колонка авторов строк.
    Blame,
    /// Строка ссылки на запрос в строке статуса; в окне просмотра - список изменённых файлов в
    /// панели.
    Changes,
    /// Файлы, изменённые от ревизии просмотра: `git diff --name-status`.
    Reviewed(Answer<GitSaid>),
    /// Текущая ветка, локальные ветки, есть ли каталог `.git`.
    Heads(Answer<Heads>),
    /// Состояния файлов на вопрос с этим номером.
    Statuses(u64, Answer<GitSaid>),
    /// Авторы строк текста `revision`.
    Blamed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitSaid>,
    },
    /// Строки текста `revision`, изменённые от ревизии просмотра.
    Diffed {
        path: PathBuf,
        revision: u64,
        answer: Answer<GitSaid>,
    },
    /// F7, Shift+F7: к следующему (1) или прошлому (-1) изменённому месту показанного текста.
    Jump(isize),
    /// Слежка за каталогом `.git`.
    Seen(Watched),
    /// Ответ `Need` о программе git.
    Needed(Reply<Needed>),
    /// Окошко веток по действию `origin`: для перехода (`checkout`) или просмотра.
    Ask { origin: Origin, checkout: bool },
    /// Ветки origin, известные локально.
    Known(Answer<GitSaid>),
    /// Ветки origin с сервера.
    Served(Answer<GitSaid>),
    /// Проект переключён на ветку `name` либо причина отказа.
    Switched {
        name: String,
        answer: Answer<Result<(), String>>,
    },
    /// Подготовка рабочего каталога просмотра начала шаг с этим номером.
    Step(usize),
    /// Рабочий каталог просмотра готов.
    Prepared(Answer<Prepared>),
    /// Окно просмотра закрылось; отказ - словами.
    Launched(Answer<Result<(), String>>),
    /// Прочитанное из буфера обмена - окошку с этим номером.
    Pasted(u64, Pasted),
    /// Прочитанное из буфера обмена - строке ссылки с этим номером.
    Linked(u64, Pasted),
    /// Колесо над шапкой или подвалом панели файлов: листает список изменённых, как над ним.
    Wheel((MouseScrollDelta, TouchPhase)),
}

/// Текущая ветка проекта (пустая - её нет), его локальные ветки по свежести и есть ли `.git`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heads {
    pub head: String,
    pub locals: Vec<String>,
    pub repo: bool,
}
