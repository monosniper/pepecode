use std::{collections::HashMap, path::PathBuf};

use pepe_core::Encoding;
use pepe_lib::session::places::Placement;

use crate::{
    exec::{
        Reply,
        view::{Origin, Point},
        work::Answer,
    },
    popup::msg::Picked,
    system::RescuedFile,
};

#[derive(Debug)]
pub enum SessionMsg {
    /// Выход: окно и сеанс - в полосу записи, окно закрывается, когда они записаны.
    Exit,
    /// Открыть проект `root` в этом окне; о правках прежнего спросит `Guard`.
    Open(PathBuf),
    /// Ответ `Guard`, можно ли сменить проект на `root`.
    Left { root: PathBuf, reply: Reply<bool> },
    /// Прочитан сеанс проекта `root`.
    Read {
        root: PathBuf,
        answer: Answer<Box<Resume>>,
    },
    /// Прочитанный сеанс проекта `root` роздан: заказы раздачи не отброшены паникой.
    Handed(PathBuf),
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
    /// Запись окна и сеанса заказана или не нужна: заказ не отброшен паникой.
    Ordered,
    /// Выбрать папку в окошке системы.
    Choose,
    /// Ответ окошка выбора папки.
    Chosen(Answer<Option<PathBuf>>),
    /// Второе окно кончилось.
    Launched(Answer<Result<(), String>>),
    /// Меню проекта: недавние проекты и выбор папки; `at` - точка нажатия кнопки.
    Menu { origin: Origin, at: Option<Point> },
    /// Ответ меню проекта.
    Projects(Reply<Picked>),
    /// Ответ меню недавнего проекта `root` стартового экрана.
    Recalled { root: PathBuf, reply: Reply<Picked> },
    /// Окно - просмотр ветки: сеанс проекта не читается и не пишется.
    Review,
}

/// Прочитанный сеанс проекта.
#[derive(Debug, Default)]
pub struct Resume {
    /// Раскрытые каталоги.
    pub dirs: Vec<PathBuf>,
    /// Вкладки левой (при одной панели - единственной) и правой панели, которые есть на диске.
    pub tabs: Vec<PathBuf>,
    pub sides: Vec<PathBuf>,
    /// Показанное в активной панели и в другой.
    pub shown: Option<PathBuf>,
    pub other: Option<PathBuf>,
    /// Доля левой панели.
    pub share: Option<f32>,
    /// Панель файлов спрятана в полоску.
    pub hidden: bool,
    pub encodings: HashMap<PathBuf, Encoding>,
    /// Перенос строк файлов, у которых его переключали.
    pub wraps: Vec<(PathBuf, bool)>,
    /// Места файлов, давние - первыми.
    pub places: Vec<(PathBuf, Placement)>,
}
