use std::{collections::HashMap, path::PathBuf};

use pepe_core::FileEncoding;
use pepe_lib::{infra::failure::Failure, session::file_view_states::FileViewState};

use crate::{
    exec::{
        AfterExit, Reply,
        view::{OpenCause, Point},
        work::Answer,
    },
    panes::msg::TabOrder,
    popup::msg::PopupAnswer,
    search::view::RecentScopesView,
    system::RescuedFiles,
};

#[derive(Debug)]
pub enum SessionMsg {
    /// Выйти: окно закроется, когда записаны его размер и сеанс, а потом сделает названное.
    Exit(AfterExit),
    /// Открыть проект `root` в этом окне; о правках прежнего спросит `UnsavedChanges`.
    Open(PathBuf),
    /// Открыть каталог запроса на слияние `root`: сеанса у него нет, и среди недавних проектов его
    /// не бывает.
    OpenReview(PathBuf),
    /// `UnsavedChanges` ответил, можно ли сменить проект на `root`.
    SwitchAnswered { root: PathBuf, reply: Reply<bool> },
    /// Прочитан сеанс проекта `root`.
    Read {
        root: PathBuf,
        answer: Answer<Result<Box<SavedSession>, Failure>>,
    },
    /// Прочитанный сеанс проекта `root` восстановлен: паника не отбросила отправленное компонентам.
    Restored(PathBuf),
    /// Прочитан список недавних проектов: каталог и подпись каждого.
    Recent(Answer<Vec<(PathBuf, String)>>),
    /// После сбоя осталась аварийная копия файлов проекта `root`.
    Rescued {
        root: PathBuf,
        answer: Answer<RescuedFiles>,
    },
    /// Пользователь ответил об аварийной копии.
    RescueAnswered(Reply<PopupAnswer>),
    /// Запись в каталог состояния кончилась.
    StateWritten,
    /// Проект убран из файла недавних; `false` - файл не записан.
    RecentForgotten(bool),
    /// Записан ли сеанс.
    SessionWritten(Answer<bool>),
    /// Кончилась запись аварийной копии текста `path` ревизии `revision`; `false` - не удалась.
    CopyWritten {
        path: PathBuf,
        revision: u64,
        answer: Answer<bool>,
    },
    /// Запись окна и сеанса поставлена в очередь или не понадобилась: паника её не отбросила.
    SaveQueued,
    /// Выбрать директорию в окошке системы.
    Choose,
    /// Директория выбрана; `None` - выбор отменён, ошибка - окно не открылось.
    FolderChosen(Answer<Result<Option<PathBuf>, Failure>>),
    /// Процесс второго окна завершился.
    LaunchFinished(Answer<Result<(), Failure>>),
    /// Открыть меню проекта: недавние проекты и выбор директории; `at` - точка нажатия кнопки.
    Menu {
        origin: OpenCause,
        at: Option<Point>,
    },
    /// Пользователь ответил в меню проекта.
    ProjectMenuAnswered(Reply<PopupAnswer>),
    /// Пользователь ответил в меню недавнего проекта `root` на стартовом экране.
    RecentMenuAnswered {
        root: PathBuf,
        reply: Reply<PopupAnswer>,
    },
}

/// Прочитанный сеанс проекта.
#[derive(Debug, Default)]
pub struct SavedSession {
    /// Каталоги, раскрытые в дереве.
    pub dirs: Vec<PathBuf>,
    /// Вкладки панелей без файлов, которых на диске больше нет.
    pub tabs: TabOrder,
    /// Те из вкладок, о чьих файлах не удалось узнать, есть ли они, с номерами панелей.
    pub unavailable_tabs: Vec<(usize, PathBuf)>,
    /// Панель файлов свёрнута.
    pub panel_collapsed: bool,
    pub encodings: HashMap<PathBuf, FileEncoding>,
    /// Включён ли перенос строк у файлов, где его переключали.
    pub wraps: Vec<(PathBuf, bool)>,
    /// Недавние маски и директории поиска по проекту.
    pub recent_scopes: RecentScopesView,
    /// Места файлов от давних к новым.
    pub file_view_states: Vec<(PathBuf, FileViewState)>,
}
