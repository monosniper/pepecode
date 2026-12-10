//! События фоновых потоков для цикла событий окна и работа, которую закрывает каждое.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Entry};
use pepe_ui::git_status::GitStatuses;

use crate::{
    chrome::{menu, status},
    files::{
        disk_changes, file_ops,
        save::{self, Stamp},
    },
    lang::{checks, code_nav, hover, syntax},
    project::session,
    search::{project_search, prompt},
    vcs::git::Blames,
    viewers::picture::Picture,
};
use file_ops::FileOpResult;
use prompt::Hit;
use status::BackgroundWork;

/// Отправка событий фоновых потоков в цикл событий окна.
pub type Proxy = crate::infra::proxy::Proxy<Event>;

/// Результат работы фонового потока.
pub enum Event {
    /// Файлы: чтение, запись, диск.
    File(FileEvent),
    /// Проект: недавние, выбор папки, сеанс, сохранённое после сбоя.
    Project(ProjectEvent),
    /// Поиск: в файле, файлы проекта, по проекту.
    Search(SearchEvent),
    /// Язык текста: подсветка, проверки, подсказки, родители и наследники, предпросмотр.
    Lang(LangEvent),
    /// Git: ветки, просмотр ветки, авторы и изменённые строки.
    Vcs(VcsEvent),
    /// Просмотрщики: картинки, видео, PDF, архивы.
    View(ViewEvent),
    /// Языковые серверы.
    Lsp(LspEvent),
    /// Чаты Claude.
    Claude(ClaudeEvent),
    /// Обвязка окна: буфер обмена, настройки, окружение, значок, места, ошибки потоков.
    Chrome(ChromeEvent),
}

/// Файлы: чтение, запись, диск.
pub enum FileEvent {
    /// Файл прочитан для вкладки, либо путь и текст ошибки.
    Loaded(Result<Buffer, (PathBuf, String)>),
    /// Содержимое каталога для дерева файлов либо текст ошибки; `true` - чтение начинало
    /// работу `Listing` (не молчаливое).
    Listed(PathBuf, Result<Vec<Entry>, String>, bool),
    /// Изменения на диске: пути, которых они коснулись, и признак потерянных событий.
    Disk(Vec<crate::platform::Change>, bool),
    /// Файл вкладки сверен с диском: путь, состояние текста на момент сверки и итог.
    Rechecked(PathBuf, u64, disk_changes::DiskCheck),
    /// Текст файла прочитан с диска по выбору стереть правки вкладки.
    Restored(Result<Buffer, String>, u64, Option<Stamp>),
    /// Отметка диска о файле на момент его чтения или записи; `None` - файла нет.
    StampRead(PathBuf, Option<Stamp>),
    /// Итог создания, переименования или удаления файла либо текст ошибки.
    FileOp(Result<FileOpResult, String>),
    /// По каждому записанному файлу: состояние редактора, попавшее на диск, либо текст ошибки.
    Saved(Vec<(PathBuf, Result<u64, save::SaveError>)>),
}

/// Проект: недавние, выбор папки, сеанс, сохранённое после сбоя.
pub enum ProjectEvent {
    /// Недавние проекты для стартового экрана: каталог и его подпись.
    Recent(Vec<(PathBuf, String)>),
    /// Ответ диалога выбора папки: каталог, `None`, если диалог закрыт, либо текст ошибки.
    Chosen(Option<PathBuf>),
    /// Прочитан прошлый сеанс проекта: раскрытые каталоги, вкладки панелей, показанные вкладки.
    SessionRead(session::Resume),
    /// Сохранённое после сбоя для проекта с этим корнем.
    RescueFound(PathBuf, Vec<crate::project::rescue_files::RescuedFile>),
}

/// Поиск: в файле, файлы проекта, по проекту.
pub enum SearchEvent {
    /// Вхождения поиска в показанном файле: номер запроса, номер текста, строка и столбцы
    /// начала и конца.
    Found(u64, u64, Vec<(usize, usize, usize)>),
    /// Файлы проекта, подходящие к набранному: номер запроса и пути от корня, лучшие первыми.
    FilesRanked(u64, Vec<String>),
    /// Найденное поиском по проекту: номер запроса, искомое, строки, есть ли их больше и
    /// близкое имя из проекта, если не нашлось ничего.
    ProjectSearchDone(u64, project_search::SearchResults),
    /// Итог замены по проекту.
    Replaced(project_search::ReplaceResult),
    /// Файлы проекта с этим корнем, пути от корня: для быстрого открытия; обрезан ли список
    /// обхода без git.
    Files(PathBuf, Vec<String>, bool),
}

/// Язык текста: подсветка, проверки, подсказки, родители и наследники, предпросмотр.
pub enum LangEvent {
    /// Замечания своих проверок по файлам; `true` - проверена вся область из настроек.
    Checked(checks::CheckResults),
    /// Строки подсказки о слове готовы: номер ожидания и подсказка.
    HoverReady(u64, hover::Info),
    /// Цвета подсветки синтаксиса файла с номером его разобранного текста либо текст ошибки.
    Highlighted(PathBuf, u64, Result<syntax::ParseResult, String>),
    /// Цвета строк файла без вкладки для кусков его кода.
    FileColored(PathBuf, std::sync::Arc<syntax::Colors>),
    /// Текст разобран для предпросмотра справа. Поток разбирает просьбы по порядку, так что
    /// пришедшее - не старее показанного.
    Preview(PathBuf, crate::viewers::preview::Preview),
    /// Найден родитель (интерфейс или класс), названный в файле: файл, имя родителя и что
    /// объявлено в его файле.
    ParentFound(PathBuf, String, code_nav::Declared),
    /// Прочитаны наследники класса файла: файл, имя класса, файлы наследников и что в них
    /// объявлено.
    HeirsFound(PathBuf, String, Vec<code_nav::Declared>),
}

/// Git: ветки, просмотр ветки, авторы и изменённые строки.
pub enum VcsEvent {
    /// Ветки origin: известные локально, затем с сервера; `None` - чтение закончено.
    Branches(Option<Vec<String>>),
    /// Текущая ветка проекта и его локальные ветки.
    Heads(String, Vec<String>, bool),
    /// Проект переключён на ветку либо причина отказа.
    Switched(Result<String, String>),
    /// Рабочий каталог с веткой или запросом на слияние готов: его путь и ревизия, от которой
    /// считать изменения, либо текст ошибки.
    ReviewReady(Result<(PathBuf, Option<String>, String), String>),
    /// Подготовка просмотра дошла до шага с этим номером.
    ReviewStep(usize),
    /// Файлы, изменённые от ревизии просмотра, и их состояния.
    ReviewFiles(Vec<Hit>, Arc<GitStatuses>),
    /// Состояния файлов рабочего каталога и номер вопроса о них.
    Statuses(u64, Arc<GitStatuses>),
    /// Строки файла, изменённые от ревизии просмотра.
    ReviewChangedLines(PathBuf, Vec<usize>),
    /// Кто менял строки файла, по записи на строку (у файла вне репозитория список пуст), и
    /// номер вопроса.
    BlameReady(PathBuf, u64, Blames),
}

/// Просмотрщики: картинки, видео, PDF, архивы.
pub enum ViewEvent {
    /// Картинка из файла декодирована, либо текст ошибки.
    PictureDecoded(PathBuf, Result<Picture, String>),
    /// PDF разобран, либо текст ошибки.
    PdfOpened(PathBuf, Result<crate::viewers::pdf::Document, String>),
    /// Страница или миниатюра PDF нарисована: файл, что просили нарисовать, и картинка.
    PdfPage(PathBuf, crate::viewers::pdf::Job, Arc<Picture>),
    /// Открывается архив: вкладка показывает его, пока читается содержимое.
    ArchiveOpened(PathBuf, crate::viewers::archive::Format),
    /// Содержимое архива прочитано, либо текст, почему предпросмотра нет; имя папки, в которую
    /// он распакуется.
    ArchiveListed(
        PathBuf,
        Result<crate::viewers::archive::Listing, String>,
        String,
    ),
    /// Видео: кадр-превью и строка сведений о нём.
    Video(PathBuf, Result<Picture, String>, String),
    /// Архив распакован: в эту папку или файл, либо текст ошибки; имя для следующей распаковки.
    Unpacked(PathBuf, Result<PathBuf, String>, String),
}

/// Языковые серверы.
pub enum LspEvent {
    /// Команда языкового сервера модуля языка с этим номером готова; `None` - сервера нет.
    CommandReady(usize, Result<Option<crate::lsp::Program>, String>),
    /// Ответ языкового сервера с этим номером запуска.
    Reply(u64, serde_json::Value),
    /// Языковой сервер с этим номером запуска завершился.
    Stopped(u64),
}

/// Чаты Claude.
pub enum ClaudeEvent {
    /// Сохранённые чаты Claude для списка в панели файлов.
    Chats(Vec<Hit>),
    /// Событие чата Claude со стенограммой по этому пути.
    Chat(PathBuf, crate::chat::ChatUpdate),
    /// Запуск чата Claude со стенограммой по этому пути готов либо текст ошибки.
    Launched(PathBuf, Result<crate::chat::Launch, String>),
}

/// Обвязка окна: буфер обмена, настройки, окружение, значок, места, ошибки потоков.
pub enum ChromeEvent {
    /// Ответ на запрос вставки: текст, `None`, если вставлять нечего, либо текст ошибки.
    PasteReply(Result<Option<String>, String>),
    /// Строки кода мест всплывающего списка: номер списка и строки.
    PlaceLines(u64, Vec<menu::PlaceLine>),
    /// Текст отчёта о подключениях.
    ConnectionsReport(String),
    /// Итог проверки окружения.
    EnvironmentChecked(Vec<crate::platform::environment::Requirement>),
    /// Установка недостающего закончилась: чего не хватало, что повторить, итог.
    Installed(
        crate::chrome::need::Lack,
        crate::chrome::need::Again,
        crate::chrome::need::Installed,
    ),
    /// Значок приложения для заголовка окна прочитан.
    Favicon(Picture),
    /// Файл настроек записан с экрана настроек: его новый текст.
    SettingsWritten(Result<String, String>),
    /// Ошибка фонового потока, которую надо показать в строке статуса.
    Failed(String),
    /// Фоновый поток с этим именем запаниковал.
    ThreadPanicked(String),
}

/// Работа, которую закрывает событие `event`. У поиска одна подпись на три вида запросов,
/// и каждый начатый получает ровно один ответ: число идущих поисков сходится.
pub(crate) fn finished(event: &Event) -> Option<BackgroundWork> {
    match event {
        Event::File(FileEvent::Loaded(_)) => Some(BackgroundWork::Opening),
        Event::Chrome(ChromeEvent::SettingsWritten(_)) => Some(BackgroundWork::SavingSettings),
        Event::File(FileEvent::Listed(.., true)) => Some(BackgroundWork::Listing),
        Event::File(FileEvent::Saved(_)) => Some(BackgroundWork::Saving),
        Event::Project(ProjectEvent::Chosen(_)) => Some(BackgroundWork::Choosing),
        Event::Vcs(VcsEvent::ReviewReady(_)) => Some(BackgroundWork::Viewing),
        Event::Vcs(VcsEvent::Switched(_)) => Some(BackgroundWork::Switching),
        Event::Chrome(ChromeEvent::ConnectionsReport(_)) => Some(BackgroundWork::Connecting),
        Event::Chrome(ChromeEvent::EnvironmentChecked(_)) => {
            Some(BackgroundWork::CheckingEnvironment)
        }
        Event::View(ViewEvent::Video(..)) => Some(BackgroundWork::ReadingVideoFrame),
        Event::Chrome(ChromeEvent::Installed(..)) => Some(BackgroundWork::Installing),
        Event::Search(SearchEvent::Found(..))
        | Event::Search(SearchEvent::Files(..))
        | Event::Claude(ClaudeEvent::Chats(_)) => Some(BackgroundWork::Searching),
        Event::Search(SearchEvent::Replaced(_)) => Some(BackgroundWork::Replacing),
        Event::File(FileEvent::FileOp(Ok(file_ops::FileOpResult::Transferred {
            copy: true,
            ..
        }))) => Some(BackgroundWork::Copying),
        Event::File(FileEvent::FileOp(Ok(file_ops::FileOpResult::Transferred {
            copy: false,
            ..
        }))) => Some(BackgroundWork::Moving),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::busy;

    #[test]
    fn quiet_listing_leaves_started_listing_alone() {
        let mut busy = busy::Busy::default();
        busy.start(BackgroundWork::Listing);
        let quiet = Event::File(FileEvent::Listed(
            PathBuf::from("/a"),
            Ok(Vec::new()),
            false,
        ));
        assert!(finished(&quiet).is_none_or(|work| !busy.finish(work)));
        assert!(busy.has(BackgroundWork::Listing));
        let loud = Event::File(FileEvent::Listed(PathBuf::from("/a"), Ok(Vec::new()), true));
        assert!(finished(&loud).is_some_and(|work| busy.finish(work)));
        assert!(busy.is_empty());
    }
}
