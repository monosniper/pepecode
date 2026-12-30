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
    session::view::SavedReviewView,
    system::RescuedFiles,
};

#[derive(Debug)]
pub enum SessionMsg {
    /// Выйти: окно закроется, когда записаны его размер и сеанс, а потом сделает названное.
    Exit(AfterExit),
    /// Открыть проект `root` в этом окне; о правках прежнего спросит `UnsavedChanges`.
    Open(PathBuf),
    /// Открыть запрос на слияние: его сеанс хранится по ссылке, а среди недавних проектов его
    /// копии просмотра не бывает.
    OpenReview(OpenedReview),
    /// Копия просмотра вот-вот переключится на другой запрос: записать сеанс прежнего, пока его
    /// файлы на месте.
    LeaveReview,
    /// Другой запрос не открылся: копия просмотра осталась у прежнего, а без него открыт проект.
    KeepReview,
    /// В той же копии просмотра теперь другой запрос, а вкладки прежнего закрыты.
    ReplaceReview(OpenedReview),
    /// Редактор запущен: открыть запрос по этой ссылке, а без неё - тот, с которым окно проекта
    /// закрыли.
    RestoreReview(Option<String>),
    /// Прочитана ссылка на запрос, с которым закрыли окно проекта `root`.
    LeftReviewRead {
        root: PathBuf,
        answer: Answer<Option<String>>,
    },
    /// `UnsavedChanges` ответил, можно ли сменить проект на `root`.
    SwitchAnswered { root: PathBuf, reply: Reply<bool> },
    /// Прочитан сеанс проекта `root`.
    Read {
        root: PathBuf,
        answer: Answer<Result<Box<SavedSession>, Failure>>,
    },
    /// Прочитанный сеанс проекта `root` восстановлен: паника не отбросила отправленное компонентам.
    /// Остальное о запросе на слияние - `review`.
    Restored {
        root: PathBuf,
        review: Box<SavedReviewView>,
    },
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

/// Запрос на слияние, открытый в копии просмотра `root`.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenedReview {
    pub root: PathBuf,
    pub link: String,
    /// Последний коммит запроса и ревизия, от которой считаются его изменения.
    pub head: String,
    pub base: String,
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
    /// Остальное о запросе на слияние; у проекта пусто.
    pub review: SavedReviewView,
}
