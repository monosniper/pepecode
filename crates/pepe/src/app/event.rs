//! События фоновых потоков для цикла событий окна и работа, которую закрывает каждое.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Entry};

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
use file_ops::Filed;
use prompt::Hit;
use status::Work;

/// Отправка событий фоновых потоков в цикл событий окна.
pub type Proxy = crate::infra::proxy::Proxy<Event>;

/// Результат работы фонового потока.
pub enum Event {
    /// Файл прочитан для вкладки, либо путь и текст ошибки.
    Loaded(Result<Buffer, (PathBuf, String)>),
    /// Ответ на запрос вставки: текст, `None`, если вставлять нечего, либо текст ошибки.
    Pasted(Result<Option<String>, String>),
    /// Содержимое каталога для дерева файлов либо текст ошибки; `true` - чтение начинало
    /// работу `Listing` (не молчаливое).
    Listed(PathBuf, Result<Vec<Entry>, String>, bool),
    /// Недавние проекты для стартового экрана: каталог и его подпись.
    Recent(Vec<(PathBuf, String)>),
    /// Ответ диалога выбора папки: каталог, `None`, если диалог закрыт, либо текст ошибки.
    Chosen(Result<Option<PathBuf>, String>),
    /// Вхождения поиска в показанном файле: номер запроса, номер текста, строка и столбцы
    /// начала и конца.
    Found(u64, u64, Vec<(usize, usize, usize)>),
    /// Файлы проекта, подходящие к набранному: номер запроса и пути от корня, лучшие первыми.
    Ranked(u64, Vec<String>),
    /// Строки кода мест всплывающего списка: номер списка и строки.
    PlaceLines(u64, Vec<menu::PlaceLine>),
    /// Строки, найденные поиском по проекту: номер запроса, строки, есть ли их больше и
    /// близкое имя из проекта, если не нашлось ничего.
    Grepped(u64, Vec<project_search::Line>, bool, Option<String>),
    /// Итог замены по проекту.
    Replaced(project_search::Replaced),
    /// Замечания своих проверок по файлам; `true` - проверена вся область из настроек.
    Checked(checks::Checked),
    /// Строки подсказки о слове готовы: номер ожидания и подсказка.
    Informed(u64, hover::Info),
    /// Файлы проекта с этим корнем, пути от корня: для быстрого открытия; обрезан ли список
    /// обхода без git.
    Files(PathBuf, Vec<String>, bool),
    /// Цвета подсветки синтаксиса файла с номером его разобранного текста либо текст ошибки.
    Colored(PathBuf, u64, Result<syntax::Parsed, String>),
    /// Ветки origin: известные локально, затем с сервера; `None` - чтение закончено.
    Branches(Option<Vec<String>>),
    /// Текущая ветка проекта и его локальные ветки.
    Heads(String, Vec<String>),
    /// Проект переключён на ветку либо причина отказа.
    Switched(Result<String, String>),
    /// Рабочий каталог с веткой или запросом на слияние готов: его путь и ревизия, от которой
    /// считать изменения, либо текст ошибки.
    Viewed(Result<(PathBuf, Option<String>, String), String>),
    /// Подготовка просмотра дошла до шага с этим номером.
    Step(usize),
    /// Текст отчёта о подключениях.
    Connected(String),
    /// Итог проверки окружения.
    Surveyed(Vec<crate::platform::environment::Need>),
    /// Файлы, изменённые от ревизии просмотра.
    Reviewed(Vec<Hit>),
    /// Строки файла, изменённые от ревизии просмотра.
    Changed(PathBuf, Vec<usize>),
    /// Кто менял строки файла, по записи на строку (у файла вне репозитория список пуст), и
    /// номер вопроса.
    Blamed(PathBuf, u64, Blames),
    /// Картинка из файла декодирована, либо текст ошибки.
    Pictured(PathBuf, Result<Picture, String>),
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
    /// Текст разобран для предпросмотра справа. Поток разбирает просьбы по порядку, так что
    /// пришедшее - не старее показанного.
    Preview(PathBuf, crate::viewers::preview::Preview),
    /// Видео: кадр-превью и строка сведений о нём.
    Video(PathBuf, Result<Picture, String>, String),
    /// Архив распакован: в эту папку или файл, либо текст ошибки; имя для следующей распаковки.
    Unpacked(PathBuf, Result<PathBuf, String>, String),
    /// Значок приложения для заголовка окна прочитан.
    Favicon(Picture),
    /// Изменения на диске: пути, которых они коснулись, и признак потерянных событий.
    Disk(Vec<crate::platform::Change>, bool),
    /// Файл вкладки сверен с диском: путь, состояние текста на момент сверки и итог.
    Rechecked(PathBuf, u64, disk_changes::Recheck),
    /// Текст файла прочитан с диска по выбору стереть правки вкладки.
    Restored(Result<Buffer, String>, u64, Option<Stamp>),
    /// Отметка диска о файле на момент его чтения или записи; `None` - файла нет.
    Stamped(PathBuf, Option<Stamp>),
    /// Итог создания, переименования или удаления файла либо текст ошибки.
    Filed(Result<Filed, String>),
    /// Прочитан прошлый сеанс проекта: раскрытые каталоги, вкладки панелей, показанные вкладки.
    Resumed(session::Resume),
    /// Файл настроек записан с экрана настроек: его новый текст.
    Tuned(Result<String, String>),
    /// Найден интерфейс, названный в файле: файл, имя интерфейса и что в нём объявлено.
    Parented(PathBuf, String, code_nav::Parent),
    /// Сохранённые чаты Claude для списка в панели файлов.
    Chats(Vec<Hit>),
    /// Событие чата Claude со стенограммой по этому пути.
    Chat(PathBuf, crate::chat::Told),
    /// Запуск чата Claude со стенограммой по этому пути готов либо текст ошибки.
    Launched(PathBuf, Result<crate::chat::Launch, String>),
    /// Команда языкового сервера модуля языка с этим номером готова; `None` - сервера нет.
    Provided(usize, Result<Option<crate::lsp::Program>, String>),
    /// Ответ языкового сервера с этим номером запуска.
    Served(u64, serde_json::Value),
    /// Языковой сервер с этим номером запуска завершился.
    Stopped(u64),
    /// Ошибка фонового потока, которую надо показать в строке статуса.
    Failed(String),
    /// Сохранённое после сбоя для проекта с этим корнем.
    Rescued(PathBuf, Vec<crate::project::rescue_files::Rescued>),
    /// Фоновый поток с этим именем запаниковал.
    Fallen(String),
    /// По каждому записанному файлу: состояние редактора, попавшее на диск, либо текст ошибки.
    Saved(Vec<(PathBuf, Result<u64, save::Refused>)>),
}

/// Работа, которую закрывает событие `event`. У поиска одна подпись на три вида запросов,
/// и каждый начатый получает ровно один ответ: число идущих поисков сходится.
pub(crate) fn finished(event: &Event) -> Option<Work> {
    match event {
        Event::Loaded(_) => Some(Work::Opening),
        Event::Tuned(_) => Some(Work::Tuning),
        Event::Listed(.., true) => Some(Work::Listing),
        Event::Saved(_) => Some(Work::Saving),
        Event::Chosen(_) => Some(Work::Choosing),
        Event::Viewed(_) => Some(Work::Viewing),
        Event::Switched(_) => Some(Work::Switching),
        Event::Connected(_) => Some(Work::Connecting),
        Event::Surveyed(_) => Some(Work::Surveying),
        Event::Video(..) => Some(Work::Framing),
        Event::Found(..) | Event::Files(..) | Event::Chats(_) => Some(Work::Searching),
        Event::Replaced(_) => Some(Work::Replacing),
        Event::Filed(Ok(file_ops::Filed::Carried { copy: true, .. })) => Some(Work::Copying),
        Event::Filed(Ok(file_ops::Filed::Carried { copy: false, .. })) => Some(Work::Moving),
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
        busy.start(Work::Listing);
        let quiet = Event::Listed(PathBuf::from("/a"), Ok(Vec::new()), false);
        assert!(finished(&quiet).is_none_or(|work| !busy.finish(work)));
        assert!(busy.has(Work::Listing));
        let loud = Event::Listed(PathBuf::from("/a"), Ok(Vec::new()), true);
        assert!(finished(&loud).is_some_and(|work| busy.finish(work)));
        assert!(busy.is_empty());
    }
}
