use std::{collections::HashMap, path::PathBuf};

use pepe_core::FileEncoding;
use pepe_lib::session::file_view_states::FileViewState;

use crate::{
    exec::{
        Reply,
        view::{OpenCause, Point},
        work::Answer,
    },
    popup::msg::PopupAnswer,
    system::RescuedFile,
};

#[derive(Debug)]
pub enum SessionMsg {
    /// Выход: окно и сеанс - в очередь записи, окно закрывается, когда они записаны.
    Exit,
    /// Открыть проект `root` в этом окне; о правках прежнего спросит `UnsavedChanges`.
    Open(PathBuf),
    /// Ответ `UnsavedChanges`, можно ли сменить проект на `root`.
    SwitchAnswered { root: PathBuf, reply: Reply<bool> },
    /// Прочитан сеанс проекта `root`.
    Read {
        root: PathBuf,
        answer: Answer<Box<SavedSession>>,
    },
    /// Прочитанный сеанс проекта `root` восстановлен: отправленное компонентам не отброшено паникой.
    Restored(PathBuf),
    /// Прочитан список недавних проектов: каталог и его подпись.
    Recent(Answer<Vec<(PathBuf, String)>>),
    /// Найдена аварийная копия после сбоя для проекта `root`.
    Rescued {
        root: PathBuf,
        answer: Answer<Vec<RescuedFile>>,
    },
    /// Ответ окошка об аварийной копии.
    RescueAnswered(Reply<PopupAnswer>),
    /// Работа каталога состояния кончилась.
    StateWritten,
    /// Запись окна и сеанса поставлена в очередь или не нужна: паника её не отбросила.
    SaveQueued,
    /// Выбрать папку в окошке системы.
    Choose,
    /// Ответ окошка выбора папки.
    FolderChosen(Answer<Option<PathBuf>>),
    /// Второе окно кончилось.
    LaunchFinished(Answer<Result<(), String>>),
    /// Меню проекта: недавние проекты и выбор папки; `at` - точка нажатия кнопки.
    Menu {
        origin: OpenCause,
        at: Option<Point>,
    },
    /// Ответ меню проекта.
    ProjectMenuAnswered(Reply<PopupAnswer>),
    /// Ответ меню недавнего проекта `root` стартового экрана.
    RecentMenuAnswered {
        root: PathBuf,
        reply: Reply<PopupAnswer>,
    },
    /// Окно - просмотр ветки: сеанс проекта не читается и не пишется.
    Review,
}

/// Прочитанный сеанс проекта.
#[derive(Debug, Default)]
pub struct SavedSession {
    /// Раскрытые каталоги.
    pub dirs: Vec<PathBuf>,
    /// Вкладки левой (при одной панели - единственной) и правой панели, которые есть на диске.
    pub tabs: Vec<PathBuf>,
    pub right_tabs: Vec<PathBuf>,
    /// Показанное в активной панели и в другой.
    pub shown: Option<PathBuf>,
    pub shown_in_other: Option<PathBuf>,
    /// Доля левой панели.
    pub share: Option<f32>,
    /// Панель файлов свёрнута.
    pub panel_collapsed: bool,
    pub encodings: HashMap<PathBuf, FileEncoding>,
    /// Перенос строк файлов, у которых его переключали.
    pub wraps: Vec<(PathBuf, bool)>,
    /// Места файлов, давние - первыми.
    pub file_view_states: Vec<(PathBuf, FileViewState)>,
}
