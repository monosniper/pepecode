//! Сообщения `Session` и прочитанный сеанс.

use std::{collections::HashMap, path::PathBuf};

use pepe_lib::session::{places::Placement, rescue_files::RescuedFile};
use pepe_ui::keys::Act;

/// Сообщение компоненту сеанса.
#[derive(Debug)]
pub(crate) enum SessionMsg {
    /// Прочитать список недавних проектов.
    Recall,
    /// Список недавних прочитан: каталог и его подпись.
    Recent(Vec<(PathBuf, String)>),
    /// Действие клавиши на стартовом экране; `fit` - сколько строк недавних видно, `repeat` -
    /// удержание.
    WelcomeKey {
        act: Option<Act>,
        repeat: bool,
        fit: usize,
    },
    /// Нажатие на стартовом экране по месту `target`.
    WelcomeClick(crate::paint::Target),
    /// Показать системный диалог выбора папки.
    Choose,
    /// Ответ диалога выбора папки; `open` - проект в окне уже открыт.
    Chosen { chosen: Option<PathBuf>, open: bool },
    /// Выход: окно и сеанс пишутся сразу, окно закрывается.
    Exit,
    /// Поток чтения прочитал прошлый сеанс.
    Read(Box<Resume>),
    /// Поток записи окна и сеанса кончил.
    Kept,
    /// Поток записи недавних кончил.
    RecentKept,
    /// Сохранённое после сбоя.
    Rescue(Rescue),
    /// Кнопка проекта в заголовке, указатель у точки окна `at`: меню проекта под заголовком.
    ProjectMenu { at: (f64, f64) },
    /// Правая кнопка на недавнем проекте `index` стартового экрана у точки окна `at`.
    RecentMenu { index: usize, at: (f64, f64) },
    /// Ответ меню проекта или недавнего.
    Answered(crate::app::ask::Ticket, crate::app::Answer),
}

impl crate::app::ask::Message for SessionMsg {
    fn answered(ticket: crate::app::ask::Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(SessionMsg::Answered(ticket, answer))
    }
}

/// Сообщение о сохранённом после сбоя.
#[derive(Debug)]
pub(crate) enum Rescue {
    /// Найдено сохранённое для проекта с этим корнем.
    Found(PathBuf, Vec<RescuedFile>),
    /// Восстановить найденное.
    Restore(Vec<RescuedFile>),
    /// Отбросить сохранённое проекта.
    Discard,
    /// Файлы записаны: их сохранённое больше не нужно.
    Saved(Vec<PathBuf>),
}

/// Прочитанный сеанс проекта `root`.
#[derive(Debug)]
pub(crate) struct Resume {
    pub(crate) root: PathBuf,
    /// Раскрытые каталоги.
    pub(crate) dirs: Vec<PathBuf>,
    /// Вкладки левой (при одной панели - единственной) и правой панели.
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) sides: Vec<PathBuf>,
    /// Показанная вкладка и показанная в другой панели.
    pub(crate) shown: Option<PathBuf>,
    pub(crate) other: Option<PathBuf>,
    /// Доля левой панели.
    pub(crate) share: Option<f32>,
    /// Панель файлов спрятана в полоску.
    pub(crate) hidden: bool,
    /// Кодировки вкладок.
    pub(crate) encodings: HashMap<PathBuf, pepe_core::Encoding>,
    /// Перенос строк вкладок, у которых его переключали.
    pub(crate) wraps: Vec<(PathBuf, bool)>,
    /// Места вкладок и закрытых файлов, давние - первыми.
    pub(crate) places: Vec<(PathBuf, Placement)>,
}
