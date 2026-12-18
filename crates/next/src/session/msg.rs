use std::path::PathBuf;

use crate::{
    exec::{Reply, work::Answer},
    popup::msg::Picked,
    world::RescuedFile,
};

#[derive(Debug)]
pub enum SessionMsg {
    /// Выход: окно и сеанс - в полосу записи, окно закрывается, когда они записаны.
    Exit,
    /// Открыть проект `root` в этом окне; о правках прежнего спросит `Guard`.
    Open(PathBuf),
    /// Ответ `Guard`, можно ли сменить проект на `root`.
    Left { root: PathBuf, reply: Reply<bool> },
    /// Прочитан файл сеанса проекта `root`.
    Read {
        root: PathBuf,
        answer: Answer<Option<Vec<u8>>>,
    },
    /// Прочитан список недавних проектов: каталог и его подпись.
    Recent(Answer<Vec<(PathBuf, String)>>),
    /// Найдено спасённое после сбоя для проекта `root`.
    Rescued {
        root: PathBuf,
        answer: Answer<Vec<RescuedFile>>,
    },
    /// Ответ окошка о спасённом.
    Restore(Reply<Picked>),
    /// Работа каталога состояния кончилась.
    Kept,
}
