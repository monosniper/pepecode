use std::path::PathBuf;

use crate::{
    exec::{Reply, work::Answer},
    need::msg::Answer as Needed,
    world::{GitSaid, Watched},
};

#[derive(Debug)]
pub enum VcsMsg {
    /// Окно показывает изменения от ревизии `base`; `label` - что просматривается.
    Review { base: String, label: Option<String> },
    /// Колонка авторов строк.
    Blame,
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
}

/// Текущая ветка проекта (пустая - её нет), его локальные ветки по свежести и есть ли `.git`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heads {
    pub head: String,
    pub locals: Vec<String>,
    pub repo: bool,
}
