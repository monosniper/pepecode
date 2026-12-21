use std::{path::PathBuf, sync::Arc};

use pepe_core::Cursor;

use crate::{
    exec::{Reply, view::Origin, work::Answer},
    parse::msg::FileTint,
    system::{ClipboardRead, ProjectMatches, Replacement},
};

/// Вхождение: строка, первый символ и символ за последним.
pub type Place = (usize, usize, usize);

#[derive(Debug)]
pub enum SearchMsg {
    /// Строка поиска в тексте, `replace` - с полем замены; открытая открывается заново.
    Find {
        origin: Origin,
        replace: bool,
    },
    /// Окошко поиска по проекту.
    Grep {
        origin: Origin,
        replace: bool,
    },
    /// Окошко поиска файла; открытое закрывается.
    File(Origin),
    /// Закрыть открытую строку, у кого бы ни были клавиши.
    Cancel,
    /// К следующему или прошлому (`back`) вхождению.
    Step {
        back: bool,
    },
    /// Вхождения в тексте `revision`.
    Found {
        revision: u64,
        then: Then,
        answer: Answer<Vec<Place>>,
    },
    /// Замена в тексте `revision` отдана ему; `all` - сколько мест, если заменялись все.
    Replaced {
        revision: u64,
        all: Option<usize>,
    },
    /// Файлы проекта `root`, пути от него, и обрезан ли обход.
    Walked {
        root: PathBuf,
        answer: Answer<(Vec<String>, bool)>,
    },
    /// Файлы, подходящие под набранное, лучшие первыми.
    Ranked(Answer<Vec<String>>),
    Grepped(Answer<ProjectMatches>),
    /// Цвета файла найденных строк.
    Tinted {
        path: PathBuf,
        reply: Reply<FileTint>,
    },
    /// Что менять по проекту.
    Planned(Answer<Plan>),
    /// Буфер обмена прочитан для строки с этим номером.
    Pasted(u64, ClipboardRead),
}

/// Что сделать, когда вхождения найдены.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    /// Выделить ближайшее.
    Select,
    /// Оставить выделение.
    Stay,
    /// Выделить ближайшее и сказать, сколько мест заменено.
    Say(usize),
}

/// Замена по проекту: файлы на диске и правки открытых текстов.
#[derive(Debug)]
pub struct Plan {
    pub files: Vec<PathBuf>,
    pub texts: Vec<Edits>,
    pub swap: Arc<Replacement>,
}

/// Правки текста `revision` файла `path`.
#[derive(Debug)]
pub struct Edits {
    pub path: PathBuf,
    pub revision: u64,
    pub swaps: Vec<(Cursor, Cursor, String)>,
}
