//! Окно и цикл событий: кадр, применение команд, маршрутизация событий фоновых потоков по
//! модулям.

use std::{
    collections::HashMap,
    error::Error,
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Command, Cursor, Editor, Entry, Tree};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle},
    platform::wayland::WindowAttributesExtWayland,
    raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
    window::{CursorIcon, Window, WindowId},
};

use crate::{
    clipboard::Clipboard,
    git::Blames,
    paint::{self, Area, Canvas, Painter, Zone},
    picture::Picture,
    preview::Preview,
    proxy::Closed,
    save::{self, Stamp},
    scroll::{Scroller, TOUCHPAD_SPEED, WHEEL_LINES, Wheel},
    settings,
    syntax::{self, Request},
};

mod archives;
mod busy;
mod checks;
mod complete;
mod defs;
mod disk;
mod files;
mod grep;
mod guard;
mod info;
mod input;
mod jump;
mod keys;
mod menu;
mod modal;
mod moves;
mod panes;
mod pdfview;
mod pointer;
mod problems;
mod project;
mod prompt;
mod servers;
mod setup;
mod status;
mod talk;
mod text;
mod toggle;
mod vcs;
mod view;
mod welcome;
mod zoom;

use files::Filed;
use guard::{Guard, Next};
use prompt::{Ask, Hit, Prompt};
use status::Work;

/// Пустое поле ввода.
const EMPTY: paint::Input = paint::Input {
    text: "",
    caret: Some(0),
    selection: None,
};
/// Время, которое мигающий курсор виден и на которое затем скрыт.
const BLINK: Duration = Duration::from_millis(530);
/// Время после прокрутки, которое полоса прокрутки видна целиком, и время, за которое она гаснет.
const BAR_HOLD: Duration = Duration::from_secs(1);
const BAR_FADE: Duration = Duration::from_millis(200);
/// Ширина панели файлов при запуске и наименьшая, до которой её можно сузить.
const PANEL_WIDTH: f32 = 272.0;
const PANEL_MIN: f32 = 120.0;
/// Ширина колонки авторов строк в пикселях до масштабирования.
const BLAME: f32 = 160.0;
/// Пределы ширины колонки авторов, которую тянут мышью.
const BLAME_MIN: f32 = 80.0;
const BLAME_MAX: f32 = 600.0;

type Outcome = Result<(), Box<dyn Error>>;
/// Файл, состояние текста, курсор и выделение: место, в которое просили вставить текст.
type Place = (PathBuf, u64, Cursor, Option<(Cursor, Cursor)>);

/// Кто просил вставку из буфера обмена.
#[derive(Debug, PartialEq)]
enum Pasting {
    /// Редактор: место, куда легла бы вставка.
    Editor(Place),
    /// Строка ввода с этим номером.
    Prompt(u64),
}

/// То, от чего зависит раскладка окна.
#[derive(Clone, Copy)]
struct Split {
    /// Ширина панели файлов в пикселях до масштабирования; ноль - панель спрятана.
    panel: f32,
    /// Открыт проект: спрятанная панель оставляет полоску у края окна.
    project: bool,
    /// Число рядов вкладок на экране, по расчёту последнего кадра.
    tab_rows: usize,
    /// Во сколько раз интерфейс крупнее исходного: из размера шрифта в настройках.
    zoom: f32,
    /// Ширина колонки авторов строк в пикселях до масштабирования; ноль - колонки нет.
    blame: f32,
    /// Ширина, которую колонка авторов получает, когда она есть; её меняют, таская границу.
    blame_width: f32,
    /// Справа от редактора - предпросмотр Markdown.
    preview: bool,
    /// Доля места редактора под предпросмотром Markdown; её меняют, таская границу.
    share: f32,
    /// Показан файл не с текстом: над ним полоса просмотра.
    viewer: bool,
    /// Предпросмотр - таблица: он стоит отдельным островом.
    island: bool,
    /// Две панели редактора: доля левой и раскладывается ли правая; `None` - панель одна.
    halves: Option<paint::Halves>,
    /// Число рядов вкладок другой панели на экране и показан ли в ней файл не с текстом.
    other_rows: usize,
    other_viewer: bool,
}

/// Что делать с областью просмотра после команды.
#[derive(Clone, Copy)]
enum Follow {
    /// Не трогать.
    Stay,
    /// Сразу сдвинуть так, чтобы курсор был виден.
    Reveal,
    /// Проехать доездом столько строк вместе с курсором.
    Glide(f64),
}

/// Отправка событий фоновых потоков в цикл событий окна.
pub type Proxy = crate::proxy::Proxy<Event>;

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
    /// Вхождения поиска в показанном файле: номер запроса, строка и столбцы начала и конца.
    Found(u64, Vec<(usize, usize, usize)>),
    /// Файлы проекта, подходящие к набранному: номер запроса и пути от корня, лучшие первыми.
    Ranked(u64, Vec<String>),
    /// Строки кода мест всплывающего списка: номер списка и строки.
    PlaceLines(u64, Vec<menu::PlaceLine>),
    /// Строки, найденные поиском по проекту: номер запроса, строки, есть ли их больше и
    /// близкое имя из проекта, если не нашлось ничего.
    Grepped(u64, Vec<grep::Line>, bool, Option<String>),
    /// Замечания своих проверок по файлам; `true` - проверена вся область из настроек.
    Checked(checks::Checked),
    /// Строки подсказки о слове готовы: номер ожидания и подсказка.
    Informed(u64, info::Info),
    /// Файлы проекта с этим корнем, пути от корня: для быстрого открытия; обрезан ли список
    /// обхода без git.
    Files(PathBuf, Vec<String>, bool),
    /// Цвета подсветки синтаксиса файла либо текст ошибки.
    Colored(PathBuf, Result<syntax::Parsed, String>),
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
    PdfOpened(PathBuf, Result<crate::pdf::Document, String>),
    /// Страница или миниатюра PDF нарисована: файл, что просили нарисовать, и картинка.
    PdfPage(PathBuf, crate::pdf::Job, Arc<Picture>),
    /// Открывается архив: вкладка показывает его, пока читается содержимое.
    ArchiveOpened(PathBuf, crate::archive::Format),
    /// Содержимое архива прочитано, либо текст, почему предпросмотра нет; имя папки, в которую
    /// он распакуется.
    ArchiveListed(PathBuf, Result<crate::archive::Listing, String>, String),
    /// Текст разобран для предпросмотра справа. Поток разбирает просьбы по порядку, так что
    /// пришедшее - не старее показанного.
    Preview(PathBuf, crate::preview::Preview),
    /// Видео: кадр-превью и строка сведений о нём.
    Video(PathBuf, Result<Picture, String>, String),
    /// Архив распакован: в эту папку или файл, либо текст ошибки; имя для следующей распаковки.
    Unpacked(PathBuf, Result<PathBuf, String>, String),
    /// Значок приложения для заголовка окна прочитан.
    Favicon(Picture),
    /// Изменения на диске: пути, которых они коснулись, и признак потерянных событий.
    Disk(Vec<crate::watch::Change>, bool),
    /// Файл вкладки сверен с диском: путь, состояние текста на момент сверки и итог.
    Rechecked(PathBuf, u64, disk::Recheck),
    /// Текст файла прочитан с диска по выбору стереть правки вкладки.
    Restored(Result<Buffer, String>, u64, Option<Stamp>),
    /// Отметка диска о файле на момент его чтения или записи; `None` - файла нет.
    Stamped(PathBuf, Option<Stamp>),
    /// Итог создания, переименования или удаления файла либо текст ошибки.
    Filed(Result<Filed, String>),
    /// Прочитан прошлый сеанс проекта: раскрытые каталоги, вкладки панелей, показанные вкладки.
    Resumed(welcome::Resume),
    /// Файл настроек записан с экрана настроек: его новый текст.
    Tuned(Result<String, String>),
    /// Найден интерфейс, названный в файле: файл, имя интерфейса и что в нём объявлено.
    Parented(PathBuf, String, defs::Parent),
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
    /// По каждому записанному файлу: состояние редактора, попавшее на диск, либо текст ошибки.
    Saved(Vec<(PathBuf, Result<u64, save::Refused>)>),
}

struct App {
    /// История переходов и место, на которое встанет курсор открываемого файла.
    history: jump::History,
    /// Чаты Claude: работающие процессы и запросы разрешений.
    talk: talk::Talk,
    /// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
    defs: defs::Defs,
    /// Строка ввода и списки поиска: файлы проекта, найденное в файле и по проекту, предпросмотр.
    find: prompt::Finder,
    /// Мышь: где указатель, над чем, что тянут и прошлые нажатия.
    mouse: pointer::Mouse,
    /// Языковые серверы: запущенные, готовые и готовящиеся команды, ход индексации, отложенный
    /// вопрос.
    lsp: servers::Servers,
    /// Действия с файлами: что создаётся или удаляется, отметки диска, вопросы о переменах на
    /// диске.
    file_ops: files::FileOps,
    /// Сеанс: чтение и запись сохранённого, недавние проекты и выбор проекта.
    session: welcome::Session,
    /// Просмотр ветки и сведения git: ревизия сравнения, файлы просмотра, ветки, авторы строк.
    review: vcs::Vcs,
    /// Замечания: от серверов и своих проверок, сведённые, подчёркнутые, и очередь проверок.
    checks: checks::Checks,
    problems: problems::Problems,
    /// Кэш фраз дополнения.
    phrasing: complete::Phrasing,
    /// Подсказка у слова под указателем: когда показать, что показано и кэш ответов.
    hint: info::Hint,
    /// Фоновая работа и знак её хода.
    busy: busy::Busy,
    painter: Painter,
    /// Стоит раньше окна: поток буфера обмена останавливается до закрытия дисплея и при панике.
    clipboard: Option<Clipboard>,
    /// Кто ждёт ответа на запрос вставки: запросы идут по одному.
    pasting: Option<Pasting>,
    /// Сообщение о буфере обмена в строке статуса до следующего действия.
    notice: Option<String>,
    /// Вид сообщения `notice`.
    tone: paint::Tone,
    /// Очередь потока подсветки синтаксиса; `None`, когда поток остановился.
    syntax: Option<Sender<Request>>,
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    known: HashMap<PathBuf, text::Known>,
    /// Очередь потока разбора для предпросмотра справа.
    preview_queue: Option<Sender<pepe_core::Snapshot>>,
    /// Настройки, которые сейчас действуют.
    settings: settings::Settings,
    /// Всплывающий список в редакторе: меню по правой кнопке или выбор из нескольких мест.
    menu: Option<menu::Menu>,
    /// Предпросмотр справа (Markdown, таблица) включён: Ctrl+Shift+V.
    preview_shown: bool,
    /// Слежка за каталогами проекта и вкладок.
    watcher: Option<crate::watch::Watcher>,
    /// Экран настроек и запись файла настроек.
    setup: setup::Setup,
    /// Вкладки с видом вместо текста: картинка, PDF, архив.
    views: view::Views,
    /// Нарисованный кадр анимации картинки.
    shown_frame: Option<usize>,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    /// Открытые файлы в порядке вкладок и номер показанного; вкладки левой панели - первыми.
    tabs: Vec<Editor>,
    active: usize,
    /// Две панели редактора: где кончается левая, что показано в другой.
    panes: panes::Panes,
    /// Нажимаемое место, открывшее то, что открыто сейчас: повторное нажатие закрывает.
    opener: Option<(toggle::Source, toggle::Opened)>,
    /// Скрытые виды мест списка использований: помнятся до закрытия редактора.
    usages_hidden: u8,
    /// Дерево файлов проекта; с пустым корнем проект не открыт и показан стартовый экран.
    tree: Tree,
    split: Split,
    /// Ширина, с которой спрятанная панель покажется снова.
    kept: f32,
    /// Клавиши принимает панель файлов, а не редактор.
    browsing: bool,
    /// Верхний видимый ряд вкладок.
    tab_top: usize,
    /// Путь пальцев над вкладками, ещё не набравший на ряд.
    tabs_drag: f64,
    scroller: Scroller,
    /// Доезд горизонтальной прокрутки колесом, в символах.
    sideways: Scroller,
    /// Доезд и инерция прокрутки дерева файлов.
    tree_glide: Scroller,
    /// Верх области просмотра в прошлом кадре: по его смене замечается прокрутка.
    shown: f64,
    /// Время последней прокрутки или ухода указателя с полосы прокрутки; `None`, когда она погасла.
    scrolled: Option<Instant>,
    focused: bool,
    /// Время последнего действия с курсором: от него отсчитывается мигание.
    blinked: Instant,
    /// Виден ли курсор по расчёту последнего кадра.
    caret: bool,
    guard: Guard,
    /// Модальное окошко окна: несохранённые правки, удаление в корзину.
    modal: Option<modal::Modal>,
    /// Сдвиг окошка (модального или вопроса о файле) от места посреди, пока оно открыто.
    dialog_shift: (f32, f32),
    /// Вкладки во время протяжки: сдвиги соседей и призрак.
    tab_glide: panes::TabGlide,
    /// Поток, пишущий файл.
    saver: Option<JoinHandle<()>>,
    proxy: Proxy,
    error: Option<Box<dyn Error>>,
}

impl App {
    fn new(settings: settings::Settings, proxy: Proxy) -> Self {
        let mut app = App {
            history: Default::default(),
            talk: Default::default(),
            defs: Default::default(),
            find: Default::default(),
            mouse: Default::default(),
            lsp: Default::default(),
            file_ops: Default::default(),
            session: Default::default(),
            review: Default::default(),
            checks: Default::default(),
            problems: Default::default(),
            hint: Default::default(),
            phrasing: Default::default(),
            busy: Default::default(),
            painter: Painter::new(),
            clipboard: None,
            pasting: None,
            notice: None,
            tone: paint::Tone::Plain,
            syntax: Some(syntax::start(
                proxy.map(|(path, colored)| Event::Colored(path, colored)),
            )),
            views: HashMap::new(),
            shown_frame: None,
            known: HashMap::new(),
            preview_queue: None,
            settings: settings.clone(),
            setup: setup::Setup::default(),
            menu: None,
            watcher: None,
            preview_shown: true,
            surface: None,
            tabs: Vec::new(),
            active: 0,
            panes: Default::default(),
            opener: None,
            usages_hidden: 0,
            tree: Tree::new(PathBuf::new()),
            split: Split {
                panel: 0.0,
                project: false,
                tab_rows: 1,
                zoom: settings.zoom,
                blame: 0.0,
                blame_width: BLAME,
                preview: false,
                share: 0.5,
                viewer: false,
                island: false,
                halves: None,
                other_rows: 1,
                other_viewer: false,
            },
            kept: PANEL_WIDTH,
            browsing: false,
            tab_top: 0,
            tabs_drag: 0.0,
            scroller: Scroller::new(Instant::now()),
            sideways: Scroller::new(Instant::now()),
            tree_glide: Scroller::new(Instant::now()),
            shown: 0.0,
            scrolled: None,
            focused: false,
            blinked: Instant::now(),
            caret: true,
            guard: Guard::default(),
            modal: None,
            dialog_shift: (0.0, 0.0),
            tab_glide: panes::TabGlide::default(),
            saver: None,
            proxy,
            error: None,
        };
        app.painter.set_theme(app.settings.theme);
        app.painter.set_code_zoom(app.settings.code_zoom());

        app
    }

    fn open(&mut self, event_loop: &ActiveEventLoop) -> Outcome {
        let attributes = Window::default_attributes()
            .with_title(self.title())
            // Идентификатор окна совпадает с именем ярлыка `pepe.desktop`.
            .with_name("pepe", "pepe")
            // Рамку и заголовок окна рисует редактор сам.
            .with_decorations(false);
        // Окно встаёт таким, каким его закрыли: развёрнутым либо прежнего размера.
        let kept =
            crate::dirs::state().and_then(|state| fs::read_to_string(state.join("window")).ok());
        let size = kept.as_deref().and_then(|kept| {
            let (width, height) = kept.trim().split_once(' ')?;

            Some(PhysicalSize::new(
                width.parse::<u32>().ok()?,
                height.parse::<u32>().ok()?,
            ))
        });
        let attributes = match (kept.as_deref().map(str::trim), size) {
            (Some("maximized"), _) => attributes.with_maximized(true),
            (_, Some(size)) => attributes.with_inner_size(size),
            _ => attributes,
        };
        let window = event_loop.create_window(attributes)?;
        window.set_cursor(CursorIcon::Text);
        // Файлы меняют и другие программы: ядро сообщает об изменениях каталогов проекта.
        let proxy = self.proxy.map(|changed| match changed {
            Ok((paths, lost)) => Event::Disk(paths, lost),
            Err(failed) => Event::Failed(failed),
        });
        match crate::watch::Watcher::start(proxy) {
            Ok(mut watcher) => {
                watcher.watch(self.tree.root());
                self.watcher = Some(watcher);
            }
            Err(error) => log!("слежка за диском не запущена: {error}"),
        }
        // Значок заголовка - установленный значок приложения из темы значков пользователя.
        let (proxy, size) = (
            self.proxy.clone(),
            // С запасом: значок рисуется и в заголовке, и крупно на пустом редакторе, а
            // уменьшение усредняет участки - большой источник даёт чёткий край.
            if window.scale_factor() > 1.5 {
                512
            } else {
                256
            },
        );
        thread::spawn(move || {
            let path = format!("icons/hicolor/{size}x{size}/apps/pepe.png");
            let path = crate::dirs::data_home().map(|data| data.join(path));
            // Без установленного значка заголовок остаётся без него.
            if let Some(Ok(picture)) = path.map(|path| crate::picture::open(&path)) {
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Favicon(picture));
            }
        });
        let context = Context::new(event_loop.owned_display_handle())?;
        self.surface = Some(Surface::new(&context, window)?);
        let RawDisplayHandle::Wayland(display) = event_loop.display_handle()?.as_raw() else {
            return Err("буфер обмена работает только под Wayland".into());
        };
        // SAFETY: соединение с дисплеем живёт до конца цикла событий. Поток буфера обмена
        // останавливается раньше, в `exiting`; если он не остановился, процесс завершается там же,
        // не закрывая дисплей. При панике то же делает `drop` поля `clipboard`, стоящего до окна.
        self.clipboard = Some(unsafe {
            Clipboard::new(display.display.as_ptr(), self.proxy.map(Event::Pasted))
        });

        Ok(())
    }

    /// Знаки колонки номеров строк редактора `editor`: свёртки, реализации, переходы к
    /// интерфейсу. Их хватает проверке попадания указателя.
    fn signs(&self, editor: &Editor) -> paint::Decor {
        let parsed = self.known.get(editor.buffer().path());

        parsed.map_or_else(Default::default, |parsed| paint::Decor {
            foldable: Arc::clone(&parsed.foldable),
            contracts: Arc::clone(&parsed.contracts),
            ups: Arc::clone(&parsed.up_lines),
            ..paint::Decor::default()
        })
    }

    /// Оформление текста редактора `editor` по состоянию его файла. Вхождения поиска, подпись
    /// строки и изменённые строки есть только у показанной вкладки.
    fn decor(&self, editor: &Editor) -> paint::Decor {
        let path = editor.buffer().path();
        let mut decor = self.signs(editor);
        if let Some(parsed) = self.known.get(path) {
            decor.tints = parsed.plain.clone();
            decor.tokens = (parsed.tokens.as_ref())
                .filter(|known| known.fit(editor.buffer()))
                .map(|known| Arc::clone(&known.tokens));
        }
        (decor.problems, decor.starts) = (self.problems.underlined.get(path))
            .cloned()
            .unwrap_or_default();
        decor.link = (self.defs.link.as_ref())
            .filter(|(file, _)| file == path)
            .map(|(_, word)| *word);
        let shown = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.buffer().path() == path);
        if shown {
            decor.marks = Arc::clone(&self.find.found);
            decor.note = self.note();
            decor.changed = self.changed();
        }

        decor
    }

    /// Рисуется ли курсор текста: показана вкладка с текстом, клавиши не у панели файлов, нет
    /// экрана настроек, а под окошком поиска по проекту - только у предпросмотра с фокусом.
    fn caret_drawn(&self) -> bool {
        let text = self
            .shown_tab()
            .is_some_and(|editor| editor.buffer().is_supported());

        text && !self.browsing && self.setup.shown.is_none() && (!self.grepping() || self.peeking())
    }

    /// Шаги анимации и производное состояние перед кадром: мигание курсора, знак работы,
    /// колонки авторов и предпросмотра, доезды прокруток. `true` - что-то ещё едет.
    fn tick(&mut self, now: Instant) -> bool {
        self.caret = self.caret_drawn() && caret(self.focused, now - self.blinked);
        self.busy.spun = self.spin().map(|(frame, _)| frame);
        self.derive();
        let gliding = self.glide_lists(now)
            | self.pdf_step(now)
            | self.archive_step(now)
            | self.glide_tabs(now);
        // `slide` берёт всё приложение: доезд вбок на время шага вынут из него.
        let mut sideways = std::mem::replace(&mut self.sideways, Scroller::new(now));
        sideways.glide(now, |columns| self.slide(columns));
        self.sideways = sideways;
        let mut editor = self.tabs.get_mut(self.active);
        (self.scroller).glide(now, |lines| {
            (editor.as_deref_mut()).is_some_and(|editor| editor.apply(Command::Scroll(lines)))
        });
        if let Some(editor) = self.tabs.get(self.active)
            && std::mem::replace(&mut self.shown, editor.top()) != editor.top()
        {
            self.scrolled = Some(now);
        }
        if self.bar(now) == 0 {
            self.scrolled = None;
        }

        gliding
    }

    /// Раскладка из состояния: колонка авторов, предпросмотр, полоса просмотра, две панели,
    /// ряды вкладок.
    fn derive(&mut self) {
        let blamed = self.authors().is_some();
        self.split.blame = if blamed { self.split.blame_width } else { 0.0 };
        // Предпросмотр стоит справа, пока он включён и показан файл Markdown или таблица.
        let previewed = self
            .shown_tab()
            .is_some_and(|editor| crate::preview::has(editor.buffer().path()));
        self.split.preview = self.preview_shown && previewed && !self.grepping();
        self.split.viewer = self.viewing();
        self.split.island = self
            .shown_tab()
            .is_some_and(|editor| crate::preview::is_table(editor.buffer().path()));
        self.halve();
        self.slide_tabs(0, false);
    }

    /// Непрозрачность полосы прокрутки показанной вкладки: видна при прокрутке и под мышью.
    fn bar(&self, now: Instant) -> u32 {
        if self.shown_tab().is_none() {
            return 0;
        }
        let held = self.mouse.hovered || self.mouse.grabbed.is_some();

        bar_alpha(held, self.scrolled.map(|at| now - at))
    }

    fn draw(&mut self) -> Outcome {
        let now = Instant::now();
        let gliding = self.tick(now);
        let bar = self.bar(now);
        // Протягиваемая вкладка над правой половиной редактора: место новой панели.
        let target = (self.mouse.tab_drag)
            .filter(|drag| drag.moving)
            .and_then(|drag| drag.target);
        let drop_zone = (self.surface.as_ref())
            .filter(|_| target == Some(panes::TabDrop::Split))
            .map(|surface| {
                let pane = layout(surface.window(), self.split).pane;
                let half = pane.width / 2;
                paint::Area {
                    left: pane.left + half,
                    width: pane.width - half,
                    ..pane
                }
            });
        let branch_view = self.branch_popup().then(|| self.branch_lines());
        let (drop_row, tree_ghost) = (self.drop_row(), self.tree_ghost());
        // Другая панель: её показанная вкладка с оформлением, надписью, пилюлей и полосой вида.
        let len = self.tabs.len();
        let right = self.panes.right(self.active);
        let other_parts = (self.surface.as_ref())
            .and_then(|surface| other_layout(surface.window(), self.split))
            .zip(self.panes.shown_other())
            .filter(|(_, index)| *index < len);
        let other_scale =
            (self.surface.as_ref()).map_or(1.0, |surface| scale(surface.window(), self.split));
        let other = other_parts.as_ref().map(|(parts, index)| {
            let path = self.tabs[*index].buffer().path().to_owned();
            let frame = self.pdf_frame_of(parts.pane, other_scale);
            OtherPane {
                decor: self.decor(&self.tabs[*index]),
                notice: self.notice_of(&path),
                pill: self.pill_of(&path),
                bar: self.bar_texts(&path),
                bytes: self.file_ops.stamps.get(&path).map(|(_, bytes)| *bytes),
                frame,
            }
        });
        let own = self.panes.span(right, len);
        let other_span = self.panes.span(!right, len);
        // Граница под указателем или та, что тянут, и подпись ширины рядом с ней.
        let grip = match self.mouse.zone {
            _ if self.mouse.pane_sizing => Some((true, paint::Grip::Drag)),
            _ if self.mouse.resizing => Some((false, paint::Grip::Drag)),
            Zone::PaneGrip => Some((true, paint::Grip::Lit)),
            Zone::Grip => Some((false, paint::Grip::Lit)),
            _ => None,
        };
        let grip_tip = match grip {
            Some((true, paint::Grip::Drag)) => self.left_pane_width().map(|width| {
                (
                    format!("{width} px"),
                    "· двойной щелчок - поровну".to_owned(),
                )
            }),
            Some((false, paint::Grip::Drag)) => Some((
                format!("{} px", self.split.panel.round()),
                format!("· двойной щелчок - {}", PANEL_WIDTH),
            )),
            _ => None,
        };
        let (status, welcome) = (self.status_line(), self.is_welcome());
        let status_input = self.status_prompt().is_some();
        let setup = (self.setup.shown).map(|(section, row)| {
            (
                section,
                row,
                self.setup_rows(section),
                setup::settings_file(),
            )
        });
        let steps = self.review.viewing.map(|step| (step, self.steps(step)));
        let head = self.head();
        let authors = self.authors();
        let pdf_frame = self.pdf_frame();
        // Кадр анимации картинки показанной вкладки.
        let animated = self.shown_tab().and_then(|editor| {
            let path = editor.buffer().path();
            Some((path.to_owned(), self.frame_now(path)?.0))
        });
        let heading = self.heading();
        // Подсказка о слове и ошибка под указателем встают под начало слова.
        let word = (self.hint.info.as_ref())
            .map(|info| info.word)
            .or(self.hint.lingering);
        let info_at = word.and_then(|(line, column, _)| self.spot(Cursor { line, column }));
        let question = (self.question()).map(|question| question.view(self.file_ops.answer_at));
        let window_modal = self.modal_view();
        // Закрытое окошко забывает, куда его сдвигали.
        if window_modal.is_none() && question.is_none() {
            self.dialog_shift = (0.0, 0.0);
        }
        let grepping = self.grepping();
        let modal = self.listing_modal();
        let from = (self.find.grep.peek.as_ref())
            .filter(|_| grepping)
            .and_then(|peek| peek.from.as_ref())
            .and_then(|path| self.tab_of(path));
        // Окошко поиска по файлу: набранное и счётчик найденного, без счётчика - пока пусто.
        let finding = (self.find.prompt.as_ref())
            .filter(|prompt| prompt.ask == Ask::Find)
            .map(|prompt| {
                let counter = Some(self.counter())
                    .filter(|&(_, count)| count > 0 || !prompt.field.text.is_empty());

                (prompt.field.input(), counter)
            });
        // Оформление показанной вкладки и вкладки под окошком поиска по проекту.
        let shown_decor = self
            .shown_tab()
            .map_or_else(Default::default, |editor| self.decor(editor));
        let behind_decor = match from {
            Some(index) if index != self.active => self.decor(&self.tabs[index]),
            _ => shown_decor.clone(),
        };
        // Вкладка под окошком поиска по проекту или показанная: надпись, пилюля и полоса вида.
        let behind_path = match from {
            Some(index) => self.tabs.get(index),
            None => self.shown_tab().filter(|_| !grepping),
        }
        .map(|editor| editor.buffer().path().to_owned());
        let notice = behind_path.as_deref().and_then(|path| self.notice_of(path));
        let pill = behind_path.as_deref().and_then(|path| self.pill_of(path));
        let bar_texts = behind_path.as_deref().map(|path| self.bar_texts(path));
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };
        let maximized = surface.window().is_maximized();
        let size = surface.window().inner_size();
        let scale = scale(surface.window(), self.split);
        let layout = layout(surface.window(), self.split);
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        surface.resize(width, height)?;
        // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно недоступно.
        surface.window().pre_present_notify();
        let mut frame = surface.buffer_mut()?;
        let stride = size.width as usize;
        let window_area = paint::Area {
            left: 0,
            top: 0,
            width: stride,
            height: size.height as usize,
        };
        // Карта попаданий кадра: сначала части окна, поверх них - элементы по ходу отрисовки.
        self.painter.begin();
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        self.painter.regions(&mut whole, scale, &layout, maximized);
        let editor = self.tabs.get(self.active);
        // Под окошком поиска по проекту - вкладка, показанная до него: показанная сейчас
        // вкладка - файл предпросмотра в окошке.
        let behind = match from {
            Some(index) => self.tabs.get(index),
            None => editor.filter(|_| !grepping),
        };
        self.painter.flagged(Arc::clone(&self.problems.flagged));
        let mut pane = Canvas::new(&mut frame, stride, layout.pane);
        let shown_picture =
            behind.and_then(|editor| view::picture_of(&self.views, editor.buffer().path()));
        let animation = animated
            .filter(|(path, _)| behind.is_some_and(|editor| editor.buffer().path() == path))
            .map(|(_, index)| index);
        self.shown_frame = animation;
        let room = (layout.pane.width, layout.pane.height);
        let shot = shown_picture.map(|view| paint::Shot {
            picture: &view.picture,
            zoom: view.zoom_in(room),
            frame: animation.unwrap_or(0),
            video: view.video.is_some(),
        });
        self.painter.pane(
            &mut pane,
            scale,
            (behind, &behind_decor, shot, notice.as_ref()),
            self.caret && !grepping,
        );
        if let Some(editor) = behind {
            let path = editor.buffer().path();
            let bytes = self.file_ops.stamps.get(path).map(|(_, bytes)| *bytes);
            paint_views(
                &mut self.painter,
                &mut pane,
                scale,
                (&self.views, path, bytes),
                pdf_frame,
            );
        }
        if let Some(pill) = &pill {
            self.painter.view_pill(&mut pane, scale, pill);
        }
        if let Some(editor) = behind
            && bar != 0
            && !grepping
        {
            self.painter.bar(&mut pane, scale, editor, bar);
        }

        if let Some(editor) = editor.filter(|editor| editor.buffer().is_supported() && !grepping) {
            self.painter.marks(&mut pane, scale, editor, &shown_decor);
        }
        if welcome {
            self.painter
                .welcome(&mut pane, scale, &self.session.recent, self.session.picked);
        } else if self.tabs.is_empty() {
            self.painter.empty_editor(&mut pane, scale);
        }
        // Поиск по файлу - окошком в правом верхнем углу редактора.
        if let Some((input, counter)) = finding {
            self.painter.findbar(&mut pane, scale, input, counter);
        }
        if let Some(menu) = self.menu.as_ref().filter(|menu| !menu.window) {
            menu::paint_menu(&mut self.painter, &mut pane, scale, menu);
        }
        let shown = editor.map(|editor| editor.buffer().path());
        let info = (self.hint.info.as_ref())
            .filter(|info| Some(info.file.as_path()) == shown && self.menu.is_none());
        let tip = (self.problems.tip.as_ref()).filter(|_| self.menu.is_none() && editor.is_some());
        info::paint_info(&mut self.painter, &mut pane, scale, (info, tip), info_at);
        // Поиск файла - окошком посреди редактора, без предпросмотра.
        if modal {
            let root_name = (self.tree.root().file_name())
                .map_or(String::new(), |name| name.to_string_lossy().into_owned());
            let row = |index| self.find.hit_row(index, &root_name);
            let (empty, total) = self.find.hit_heading();
            let input = self
                .find
                .prompt
                .as_ref()
                .map_or(EMPTY, |prompt| prompt.field.input());
            let view = paint::FilesView {
                input,
                count: self.find.hits.len(),
                row_at: &row,
                top: self.find.hits_scroll.top(),
                picked: self.find.hit,
                empty,
                total: &total,
            };
            self.painter.files(&mut pane, scale, view);
        }
        if grepping {
            let entries = self.find.grep.entries();
            let row = |index: usize| self.find.grep.row(entries[index]);
            let typed =
                (self.find.prompt.as_ref()).is_some_and(|prompt| !prompt.field.text.is_empty());
            let status = self.find.grep.status(typed);
            let input = self
                .find
                .prompt
                .as_ref()
                .map_or(EMPTY, |prompt| prompt.field.input());
            let line = self.find.grep.lines.get(self.find.grep.picked);
            let place = line.map(|line| {
                let (dir, name) = line
                    .name
                    .rsplit_once('/')
                    .map_or(("", line.name.as_str()), |(dir, name)| (dir, name));
                (dir, name, line.line + 1)
            });
            let dir = place.map(|(dir, ..)| {
                if dir.is_empty() {
                    String::new()
                } else {
                    format!("{dir}/")
                }
            });
            let more = match self.find.grep.more {
                true => format!("показаны первые {}", self.find.grep.lines.len()),
                false => String::new(),
            };
            let view = paint::GrepView {
                input,
                focus: !(self.find.grep.peek.as_ref()).is_some_and(|peek| peek.focused),
                count: entries.len(),
                row_at: &row,
                top: self.find.grep.scroll.top(),
                picked: grep::Grep::entry_of(&entries, self.find.grep.picked),
                status: &status,
                empty: self.find.grep.empty(typed),
                guess: self
                    .find
                    .grep
                    .guess
                    .as_deref()
                    .filter(|_| entries.is_empty()),
                more: &more,
                place: place.map(|(_, name, line)| (dir.as_deref().unwrap_or(""), name, line)),
            };
            self.painter.grep(&mut pane, scale, view);
            // Предпросмотр - редактор показанной вкладки, если это файл выбранной строки.
            let picked = self
                .find
                .grep
                .lines
                .get(self.find.grep.picked)
                .map(|line| line.path.as_path());
            if let Some(editor) = editor.filter(|editor| Some(editor.buffer().path()) == picked) {
                let caret = self.caret
                    && self
                        .find
                        .grep
                        .peek
                        .as_ref()
                        .is_some_and(|peek| peek.focused);
                self.painter
                    .peek(&mut pane, scale, (editor, &shown_decor), caret);
            }
        }
        // Вопрос о файле встаёт и над модалкой настроек.
        if let Some(question) = question.as_ref().filter(|_| setup.is_none()) {
            self.dialog_shift =
                question.paint(&mut self.painter, &mut pane, scale, self.dialog_shift);
        }
        if let Some((step, rows)) = &steps {
            let rows: Vec<_> = (rows.iter())
                .map(|(text, hint)| paint::PopRow {
                    text,
                    sub: "",
                    key: hint,
                    marks: (&[], &[]),
                    sign: paint::Sign::None,
                    code: None,
                })
                .collect();
            let at = (
                layout.pane.width as f64 * 0.25,
                layout.pane.height as f64 * 0.3,
            );
            let view = paint::PopupView {
                at,
                scrolled: 0.0,
                rows: &rows,
                picked: *step,
                look: paint::Look::Menu { tall: false },
            };
            // Шаги просмотра ветки только показывают ход работы.
            self.painter.mute(true);
            self.painter.popup(&mut pane, scale, view);
            self.painter.mute(false);
        }
        if let Some(editor) = editor.filter(|_| layout.preview.width > 0) {
            let mut aside = Canvas::new(&mut frame, stride, layout.preview);
            let ready = self.known.get(editor.buffer().path());
            match ready.and_then(|parsed| parsed.preview.clone()) {
                Some(Preview::Table(shape)) => {
                    self.painter.table(&mut aside, scale, editor, &shape)
                }
                Some(Preview::Markdown(blocks)) => {
                    self.painter.markdown(&mut aside, scale, editor, &blocks);
                }
                // Ещё не разобрано: пусто, без мигания чужим содержимым.
                None => self
                    .painter
                    .markdown(&mut aside, scale, editor, &Arc::default()),
            }
        }
        let mut title = Canvas::new(&mut frame, stride, layout.title);
        let heading = paint::Heading {
            project: &heading.0,
            branch: &heading.1,
            checkout: self.review.base.is_none(),
        };
        (self.painter).title(&mut title, scale, heading, maximized);
        let mut tabs = Canvas::new(&mut frame, stride, layout.tabs);
        let places = (
            self.active.saturating_sub(own.start),
            self.tab_top,
            own.start,
        );
        let marked = &self.review.reviewed;
        let shown_tabs = &self.tabs[own.clone()];
        let ghost = self.tab_glide.ghost.map(|(index, _)| index);
        let moved = |span: &std::ops::Range<usize>| {
            let shifts = self.tab_glide.shifts.get(span.clone()).unwrap_or(&[]);
            let hidden = ghost.filter(|index| span.contains(index));
            (shifts, hidden.map(|index| index - span.start))
        };
        let own_moved = moved(&own);
        let focused = !self.browsing;
        (self.painter).tabs(
            &mut tabs, scale, shown_tabs, places, focused, marked, own_moved,
        );
        if let (Some((parts, index)), Some(other)) = (&other_parts, &other) {
            let editor = &self.tabs[*index];
            let path = editor.buffer().path();
            let mut sheet = Canvas::new(&mut frame, stride, parts.pane);
            let room = (parts.pane.width, parts.pane.height);
            let shot = view::picture_of(&self.views, path).map(|view| paint::Shot {
                picture: &view.picture,
                zoom: view.zoom_in(room),
                frame: 0,
                video: view.video.is_some(),
            });
            let parts_of = (Some(editor), &other.decor, shot, other.notice.as_ref());
            self.painter.other_pane(&mut sheet, scale, parts_of);
            let views = (&self.views, path, other.bytes);
            paint_views(
                &mut self.painter,
                &mut sheet,
                scale,
                views,
                Some(other.frame),
            );
            if let Some(pill) = &other.pill {
                self.painter.view_pill(&mut sheet, scale, pill);
            }
            let mut tabs = Canvas::new(&mut frame, stride, parts.tabs);
            let places = (
                index - other_span.start,
                self.panes.other_top,
                other_span.start,
            );
            let others = &self.tabs[other_span.clone()];
            let others_moved = moved(&other_span);
            (self.painter).tabs(
                &mut tabs,
                scale,
                others,
                places,
                false,
                marked,
                others_moved,
            );
        }
        if let Some(area) = drop_zone {
            let mut zone = Canvas::new(&mut frame, stride, area);
            self.painter.drop_zone(&mut zone);
        }
        if let (Some(editor), Some(blames), true) = (editor, &authors, layout.blame.width > 0) {
            let mut column = Canvas::new(&mut frame, stride, layout.blame);
            self.painter.authors(&mut column, scale, blames, editor);
        }
        // Дерево и список занимают панель между шапкой и подвалом.
        let above = match head.segments.is_empty() {
            true => 0,
            false => paint::footer_height(scale),
        };
        let below = paint::footer_height(scale);
        let inner = paint::Area {
            top: layout.panel.top + above,
            height: layout.panel.height.saturating_sub(above + below),
            ..layout.panel
        };
        let mut panel = Canvas::new(&mut frame, stride, inner);
        let shown = editor.map(|editor| editor.buffer().path());
        if self.find.listing {
            let rows = self
                .find
                .hits
                .iter()
                .map(|hit| (hit.label.as_str(), hit.path().unwrap_or(Path::new(""))));
            self.painter.list(
                &mut panel,
                scale,
                rows,
                self.find.hit,
                self.find.hits_scroll.top(),
            );
        } else {
            let edit = files::tree_edit(self.find.prompt.as_ref(), &self.file_ops, &self.tree);
            let marks = paint::TreeMarks {
                shown,
                focused: self.browsing,
                changed: &self.review.reviewed,
                drop: drop_row,
                cut: self.file_ops.cut(),
            };
            self.painter
                .tree(&mut panel, scale, (&self.tree, edit), marks);
        }
        let mut panel = Canvas::new(&mut frame, stride, layout.panel);
        self.painter.header(&mut panel, scale, head.view());
        self.painter.footer(&mut panel, scale);
        let problems =
            (shown_decor.problems.iter()).fold((0, 0), |(errors, warnings), place| match place.3 {
                true => (errors + 1, warnings),
                false => (errors, warnings + 1),
            });
        let status = paint::Status {
            path: &status.path,
            problems,
            text: &status.text,
            notice: (status.notice.as_ref()).map(|(text, tone)| (text.as_str(), *tone)),
            job: (status.job.as_ref()).map(|(label, percent, turn)| paint::Job {
                label,
                percent: *percent,
                turn: *turn,
            }),
            input: (self.find.prompt.as_ref())
                .filter(|_| status_input)
                .map(|prompt| prompt.field.input()),
            items: &status.items,
            served: status.served,
            position: &status.position,
        };
        let mut bottom = Canvas::new(&mut frame, stride, layout.status);
        self.painter.status(&mut bottom, scale, &status);
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        let other_layout = other_parts.as_ref().map(|(parts, _)| parts);
        self.painter
            .islands(&mut whole, scale, &layout, other_layout);
        self.painter.rail(&mut whole, scale, layout.rail);
        if let (Some(parts), Some(other)) =
            (other_layout.filter(|parts| parts.bar.height > 0), &other)
        {
            let facts: Vec<&str> = other.bar.facts.iter().map(String::as_str).collect();
            let bar = paint::ViewBar {
                name: &other.bar.name,
                facts: &facts,
                aside: &other.bar.aside,
                actions: &other.bar.actions,
            };
            let mut strip = Canvas::new(&mut frame, stride, parts.bar);
            self.painter.mute(true);
            self.painter.view_bar(&mut strip, scale, &bar);
            self.painter.mute(false);
        }
        if layout.bar.height > 0
            && let Some(texts) = &bar_texts
        {
            let facts: Vec<&str> = texts.facts.iter().map(String::as_str).collect();
            let bar = paint::ViewBar {
                name: &texts.name,
                facts: &facts,
                aside: &texts.aside,
                actions: &texts.actions,
            };
            let mut strip = Canvas::new(&mut frame, stride, layout.bar);
            self.painter.view_bar(&mut strip, scale, &bar);
        }
        let mut whole = Canvas::new(&mut frame, stride, window_area);
        if grepping {
            self.painter.grep_scrim(&mut whole, scale, layout.pane);
        }
        if let Some((panes, grip)) = grip {
            let gap = match panes {
                true => paint::pane_gap(&layout),
                false => (layout.panel.width > 0).then(|| {
                    let from = layout.panel.left + layout.panel.width;
                    (from, layout.own.left.saturating_sub(from))
                }),
            };
            if let Some((left, width)) = gap {
                let place = (left, width, layout.panel.top, layout.panel.height);
                let tip = (grip_tip.as_ref()).map(|(width, hint)| (width.as_str(), hint.as_str()));
                self.painter.splitter(&mut whole, scale, place, grip, tip);
            }
        }
        self.painter.button_tip(&mut whole, scale);
        if let Some((section, row, rows, file)) = &setup {
            let form = paint::Form {
                sections: &setup::SECTIONS,
                section: *section,
                rows,
                picked: *row,
                scroll: self.setup.scroll.top() as f32,
                file,
                editing: (self.find.prompt.as_ref())
                    .filter(|prompt| prompt.ask == Ask::Gitlab)
                    .map(|prompt| prompt.field.input()),
                shift: self.setup.shift,
            };
            self.setup.shift = self.painter.form_modal(&mut whole, scale, &form);
            if let Some(question) = &question {
                let pane = layout.pane;
                let mut pane = whole.part(pane.left, pane.top, pane.width, pane.height);
                self.dialog_shift =
                    question.paint(&mut self.painter, &mut pane, scale, self.dialog_shift);
            }
        }
        // Окошко веток - под кнопкой ветки, поверх всего окна.
        if let Some((left, lines)) = &branch_view {
            let lines: Vec<paint::BranchLine> = (lines.iter().zip(&self.find.hits))
                .map(|((label, branch), hit)| match branch {
                    Some(current) => paint::BranchLine::Branch(label, *current, &hit.letters),
                    None => paint::BranchLine::Group(label),
                })
                .collect();
            let count = lines
                .iter()
                .filter(|line| matches!(line, paint::BranchLine::Branch(..)))
                .count();
            let counter = format!("веток: {count}");
            let input = (self.find.prompt.as_ref()).map_or(EMPTY, |prompt| prompt.field.input());
            let view = paint::BranchesView {
                left: *left,
                input,
                lines: &lines,
                top: self.find.hits_scroll.top(),
                picked: self.find.hit,
                counter: &counter,
            };
            let height = (size.height as usize).saturating_sub(layout.title.height);
            let mut below = whole.part(0, layout.title.height, stride, height);
            self.painter.branches(&mut below, scale, view);
        }
        // Меню над панелью и вкладками - поверх всего окна.
        if let Some(menu) = self.menu.as_ref().filter(|menu| menu.window) {
            menu::paint_menu(&mut self.painter, &mut whole, scale, menu);
        }
        if let Some((index, at)) = self.tab_glide.ghost
            && let Some(editor) = self.tabs.get(index)
        {
            self.painter.tab_ghost(&mut whole, scale, editor, at);
        }
        if let Some((name, count)) = tree_ghost {
            let at = (self.mouse.window.x as f32, self.mouse.window.y as f32);
            let at = (
                at.0 + moves::GHOST_SHIFT * scale,
                at.1 + moves::GHOST_SHIFT * scale,
            );
            self.painter.tree_ghost(&mut whole, scale, &name, count, at);
        }
        if let Some(modal) = &window_modal {
            self.dialog_shift =
                modal.paint(&mut self.painter, &mut whole, scale, self.dialog_shift);
        }
        frame.present()?;
        // Следующий кадр нужен доезду и гаснущей полосе прокрутки.
        let moving = self.scroller.is_gliding() || self.sideways.is_gliding() || gliding;
        if moving || (1..255).contains(&bar) {
            surface.window().request_redraw();
        }

        Ok(())
    }

    /// Срабатывают наступившие сроки (проверка после набора, правка языковому серверу, подсказка
    /// о слове); возвращает ближайший оставшийся: к нему цикл событий проснётся.
    fn timers(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self.hint.linger_at.is_some_and(|at| at <= now) {
            self.hint.linger_at = None;
            self.lingered();
        }
        let (ripe, check) = self.checks.ripe(now);
        if !ripe.is_empty() {
            self.check_due(ripe);
        }
        if self.find.grep.due.is_some_and(|at| at <= now) {
            self.find.grep.due = None;
            self.grep_due();
        }
        if self.talk.retext_at.is_some_and(|at| at <= now) {
            self.retext();
        }
        let told = self.settle_servers(now);
        let unfold = self.unfold_due(now);

        (self.hint.linger_at.into_iter())
            .chain(check)
            .chain(told)
            .chain(self.find.grep.due)
            .chain(self.talk.retext_at)
            .chain(unfold)
            .min()
    }

    /// Кадр анимации картинки `path` сейчас и сколько ему ещё стоять; `None` - не анимация.
    fn frame_now(&self, path: &Path) -> Option<(usize, Duration)> {
        let view = self.picture_view(path)?;

        view.picture.frame_at(view.since.elapsed())
    }

    /// Указатель над самой вкладкой: в области редактора, и её не закрывают окошки поиска,
    /// всплывающий список, вопрос о файле или настройки.
    pub(super) fn pane_free(&self) -> bool {
        self.mouse.zone == Zone::Pane
            && !self.grepping()
            && !self.listing_modal()
            && self.menu.is_none()
            && self.question().is_none()
            && self.setup.shown.is_none()
    }

    /// Показанная вкладка.
    pub(super) fn shown_tab(&self) -> Option<&Editor> {
        self.tabs.get(self.active)
    }

    /// Путь файла показанной вкладки.
    pub(super) fn shown_path(&self) -> Option<&Path> {
        Some(self.shown_tab()?.buffer().path())
    }

    /// Показанная вкладка без несохранённых правок: номера её строк те же, что в файле на диске.
    pub(super) fn shown_clean(&self) -> Option<&Editor> {
        self.shown_tab().filter(|editor| !editor.is_dirty())
    }

    /// Закрывает вкладку файла `path`, если она без правок.
    pub(super) fn drop_if_clean(&mut self, path: &Path) {
        if let Some(index) = self
            .tab_of(path)
            .filter(|&index| !self.tabs[index].is_dirty())
        {
            self.remove_tab(index);
        }
    }

    /// Область редактора и масштаб при нынешнем размере окна; `None` - окна ещё нет.
    pub(super) fn pane_frame(&self) -> Option<(paint::Area, f32)> {
        let window = self.surface.as_ref()?.window();

        Some((pane(window, self.split), scale(window, self.split)))
    }

    /// Событие колеса или тачпада в строках при нынешнем масштабе.
    fn wheel(&self, delta: MouseScrollDelta, phase: TouchPhase) -> Wheel {
        wheel_of(delta, phase, self.line_px())
    }

    /// Высота строки кода в пикселях при нынешнем масштабе; окна ещё нет - 20.
    fn line_px(&self) -> f64 {
        self.pane_frame()
            .map_or(20.0, |(_, scale)| paint::line_height(scale) as f64)
    }

    /// Шаг доезда списков и дерева в кадре; `true` - что-то ещё едет.
    fn glide_lists(&mut self, now: Instant) -> bool {
        let page = self.finder_page();
        let tree_page = self.tree_page();
        let hits_page = self.hits_page();
        let mut gliding = self
            .find
            .hits_scroll
            .step(self.find.hits.len(), hits_page, now);
        gliding |= self
            .find
            .grep
            .scroll
            .step(self.find.grep.entries().len(), page, now);
        if let Some(menu) = &mut self.menu {
            gliding |= menu.scroll.step(menu.count(), menu::FEW, now);
        }
        gliding |= self.glide_setup(now);
        let tree = &mut self.tree;

        gliding
            | self
                .tree_glide
                .glide(now, |lines| tree.scroll(lines, tree_page))
    }

    /// `apply` там, где итог не нужен: движения курсора и клавиши правки, отказ которых молчит.
    fn apply_silently(&mut self, command: Command, follow: Follow) {
        let _ = self.apply(command, follow);
    }

    /// Правится ли текст показанной вкладки: есть вкладка текста (не стенограмма чата), нет
    /// экрана настроек и вопроса о файле - ответ на него о нынешнем тексте.
    fn editable(&self) -> bool {
        let Some(editor) = self.shown_tab() else {
            return false;
        };
        let path = editor.buffer().path();

        self.setup.shown.is_none()
            && self.question().is_none()
            && !Self::is_script(path)
            && view::ViewKind::of(path).edits_text()
    }

    /// Строк на страницу: в предпросмотре поиска по проекту - его высота, иначе - редактора.
    fn page_rows(&mut self) -> Option<usize> {
        let view = self.peek_view();
        self.page_rows_in(view)
    }

    /// Строк на страницу при уже найденной области предпросмотра `view`.
    fn page_rows_in(&self, view: Option<(usize, usize)>) -> Option<usize> {
        view.map(|view| view.0).or_else(|| {
            let window = self.surface.as_ref()?.window();
            Some(rows(window, self.split))
        })
    }

    /// Применяет команду к показанной вкладке и ведёт область просмотра за курсором. Начатое
    /// движение прерывается, предупреждение в строке статуса гаснет. Возвращает, изменился
    /// ли текст.
    #[must_use]
    fn apply(&mut self, command: Command, follow: Follow) -> bool {
        // Под модалкой настроек текст не правится и не движется.
        if self.setup.shown.is_some() || (command.changes_text() && !self.editable()) {
            return false;
        }
        // В предпросмотре поиска по проекту курсор следует за областью предпросмотра.
        let view = self.peek_view();
        let page = self.page_rows_in(view).unwrap_or(1);
        // Без окна (в тестах) команда применяется без следования области просмотра.
        let window = self.surface.as_ref().map(Surface::window);
        let Some(editor) = self.tabs.get_mut(self.active) else {
            return false;
        };
        let noticed = self.guard.acted() | self.notice.take().is_some();
        self.file_ops.closing.clear();
        // Команда меняет текст под неподвижным указателем: протяжка, продолженная после неё,
        // выделила бы не то, что пользователь тянул.
        self.mouse.dragging = false;
        self.scroller.stop();
        self.sideways.stop();
        self.blinked = Instant::now();
        let before = editor.state();
        let changed = editor.apply(command);
        let edited = editor.state() != before;
        let shift = |glide| {
            follow_cursor(
                editor.row_of(editor.cursor().line) as f64,
                editor.top(),
                (editor.rows() - 1) as f64,
                page as f64,
                glide,
            )
        };
        let scrolled = match (follow, window) {
            (Follow::Stay, _) | (_, None) => false,
            (Follow::Reveal, Some(_)) => {
                let shift = shift(0.0);

                editor.apply(Command::Scroll(shift))
            }
            (Follow::Glide(lines), Some(_)) => {
                let shift = shift(lines);
                self.scroller.push(shift, Instant::now());

                shift != 0.0
            }
        };
        // По горизонтали область просмотра встаёт к курсору сразу.
        let slid = match window {
            Some(window) if !matches!(follow, Follow::Stay) => {
                let scale = scale(window, self.split);
                let width = view.map_or(pane(window, self.split).width, |view| view.1);
                let columns = self.painter.text_columns(width, scale, editor);
                let column = paint::cursor_column(editor);
                let shift = reveal(column, column + 1.0, editor.left(), columns);

                editor.apply(Command::Shift(shift))
            }
            _ => false,
        };
        if let Some(window) = window
            && (changed || scrolled || slid || noticed)
        {
            window.request_redraw();
        }
        if edited {
            self.text_changed(self.active);
        }

        edited
    }

    /// Сдвигает область просмотра по горизонтали на `columns` символов: не левее начала строк
    /// и не правее конца самой длинной строки файла. Возвращает, сдвинулась ли она.
    fn slide(&mut self, columns: f64) -> bool {
        let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get_mut(self.active)) else {
            return false;
        };
        let window = surface.window();
        let longest = editor.buffer().longest_line();
        let visible = self.painter.text_columns(
            pane(window, self.split).width,
            scale(window, self.split),
            editor,
        );
        let shift = slide(columns, editor.left(), longest as f64 - visible);

        editor.apply(Command::Shift(shift))
    }

    /// Выполняет решение `Guard`: пишет файлы с несохранёнными правками в фоновом потоке
    /// или закрывает окно.
    fn follow(&mut self, next: Next, event_loop: &ActiveEventLoop) {
        match next {
            // Идущая запись настроек и запись вкладок затёрли бы одна другую в файле настроек:
            // вкладки ждут события `Tuned`.
            Next::Save(only) if self.busy.has(Work::Tuning) => self.setup.save_after = Some(only),
            Next::Save(only) => {
                self.begin(Work::Saving);
                let chosen = |editor: &Editor| {
                    only.as_ref()
                        .is_none_or(|paths| paths.iter().any(|path| editor.buffer().path() == path))
                };
                let dirty =
                    (self.tabs.iter_mut()).filter(|editor| editor.is_dirty() && chosen(editor));
                let jobs: Vec<save::Job> = dirty
                    .map(|editor| save::Job {
                        known: self.file_ops.stamps.get(editor.buffer().path()).copied(),
                        snapshot: editor.snapshot(),
                        state: editor.state(),
                    })
                    .collect();
                let now = Instant::now();
                for job in &jobs {
                    let path = job.snapshot.path().to_owned();
                    self.file_ops.writing.insert(path, now);
                }
                let proxy = self.proxy.map(|written| match written {
                    save::Written::Stamped(path, stamp) => Event::Stamped(path, stamp),
                    save::Written::Saved(saved) => Event::Saved(saved),
                });
                self.saver = Some(save::spawn(jobs, proxy));
            }
            Next::Ask => {
                let dirty = (self.tabs.iter())
                    .filter(|editor| editor.is_dirty())
                    .map(|editor| editor.buffer().path().to_owned())
                    .collect();
                self.ask_unsaved(true, dirty);
            }
            Next::Exit => {
                self.keep(welcome::Keep::Exit);
                event_loop.exit();
            }
            Next::Stay => {}
        }
    }

    /// Открывается файл: клавиши правки ждут его вкладку, а не правят прежнюю.
    pub(super) fn opening(&self) -> bool {
        self.busy.has(Work::Opening)
    }

    /// Началась фоновая работа: её подпись стоит в строке статуса, пока не придёт её событие.
    fn begin(&mut self, work: Work) {
        self.busy.start(work);
        self.redraw();
    }

    /// Показывает сообщение в строке статуса до следующего действия и пишет его в лог.
    fn say(&mut self, notice: String) {
        self.notify(notice, paint::Tone::Plain);
    }

    /// Сообщает об отказе или ошибке: красным со значком.
    fn fail(&mut self, notice: String) {
        self.notify(notice, paint::Tone::Error);
    }

    /// Сообщает о сделанном: с галочкой.
    fn done(&mut self, notice: String) {
        self.notify(notice, paint::Tone::Done);
    }

    fn notify(&mut self, notice: String, tone: paint::Tone) {
        log!("сообщение: {notice}");
        (self.notice, self.tone) = (Some(notice), tone);
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }

    fn is_dirty(&self) -> bool {
        self.tabs.iter().any(Editor::is_dirty)
    }

    fn fail_on(&mut self, result: Outcome, event_loop: &ActiveEventLoop) {
        if let Err(error) = result {
            self.error.get_or_insert(error);
            event_loop.exit();
        }
    }
}

/// Работа, которую закрывает событие `event`. У поиска одна подпись на три вида запросов,
/// и каждый начатый получает ровно один ответ: число идущих поисков сходится.
fn finished(event: &Event) -> Option<Work> {
    match event {
        Event::Loaded(_) => Some(Work::Opening),
        Event::Tuned(_) => Some(Work::Tuning),
        Event::Listed(.., true) => Some(Work::Listing),
        Event::Saved(_) => Some(Work::Saving),
        Event::Chosen(_) => Some(Work::Choosing),
        Event::Viewed(_) => Some(Work::Viewing),
        Event::Switched(_) => Some(Work::Switching),
        Event::Connected(_) => Some(Work::Connecting),
        Event::Video(..) => Some(Work::Framing),
        Event::Found(..) | Event::Files(..) | Event::Chats(_) => Some(Work::Searching),
        Event::Filed(Ok(files::Filed::Carried { copy: true, .. })) => Some(Work::Copying),
        Event::Filed(Ok(files::Filed::Carried { copy: false, .. })) => Some(Work::Moving),
        _ => None,
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = self.open(event_loop);
        self.fail_on(result, event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        self.session.touched = true;
        let done = finished(&event);
        if done.is_some_and(|done| self.busy.finish(done)) {
            self.redraw();
        }
        if done == Some(Work::Saving) && !self.setup.pending.is_empty() {
            let pending = std::mem::take(&mut self.setup.pending);
            self.store_all(pending);
        }
        match event {
            Event::Loaded(Ok(buffer)) => self.show(buffer),
            Event::Listed(dir, Ok(entries), _) => {
                // Каталог свернули, пока он читался: дерево не изменилось.
                if !self.tree.list(&dir, entries) {
                    return;
                }
                // Показанный каталог отслеживается: его изменения сразу попадают в дерево.
                self.watch(&dir);
                self.unfold();
                // Строк могло стать меньше, чем над областью просмотра дерева.
                self.tree_glide.stop();
                self.tree.scroll(0.0, self.tree_page());
            }
            Event::Loaded(Err((path, message))) => return self.not_loaded(&path, message),
            Event::Listed(_, Err(message), _) | Event::Failed(message) => {
                return self.fail(message);
            }
            Event::Pasted(pasted) => return self.pasted(pasted),
            Event::Recent(recent) => self.session.recent = recent,
            Event::Chosen(chosen) => return self.chosen(chosen),
            Event::Found(id, found) => return self.found(id, found),
            Event::Ranked(id, files) => return self.ranked(id, files),
            Event::PlaceLines(id, lines) => return self.place_lines(id, lines),
            Event::Grepped(id, lines, more, guess) => return self.grepped(id, lines, more, guess),
            Event::Checked(checked) => return self.checked(checked),
            Event::Informed(id, info) => return self.informed(id, info),
            Event::Files(root, files, cut) => return self.files(&root, files, cut),
            Event::Blamed(path, asked, lines) => return self.blamed(path, asked, lines),
            Event::Resumed(resume) => return self.resume(resume),
            Event::Tuned(written) => {
                self.tuned(written);
                if let Some(only) = self.setup.save_after.take() {
                    self.follow(Next::Save(only), event_loop);
                }
                return;
            }
            Event::Parented(file, interface, parent) => {
                return self.parented(file, interface, parent);
            }
            Event::Chats(chats) => return self.listed(chats),
            Event::Chat(script, told) => return self.chatted(&script, told),
            Event::Launched(script, launch) => return self.launched(script, launch),
            Event::Provided(module, command) => return self.provided(module, command),
            Event::Served(id, message) => return self.served(id, message),
            Event::Stopped(id) => return self.stopped(id),
            Event::Branches(names) => return self.branched(names),
            Event::Heads(head, locals) => return self.headed(head, locals),
            Event::Switched(switched) => return self.switched(switched),
            Event::Step(step) => self.review.viewing = self.review.viewing.map(|_| step),
            Event::Viewed(Ok((root, base, label))) => {
                self.review.viewing = None;
                self.redraw();
                return self.launch(root, base, Some(label));
            }
            Event::Viewed(Err(error)) => {
                self.review.viewing = None;
                return self.fail(error);
            }
            Event::Connected(report) => {
                self.setup.report = report.lines().map(str::to_owned).collect()
            }
            Event::Reviewed(hits) => return self.reviewed(hits),
            Event::Changed(path, lines) => return self.marked(path, lines),
            Event::Stamped(path, stamp) => return self.stamped(path, stamp),
            Event::Pictured(path, pictured) => return self.pictured(path, pictured),
            Event::PdfOpened(path, opened) => return self.pdf_opened(path, opened),
            Event::PdfPage(path, job, picture) => return self.pdf_page(&path, job, picture),
            Event::ArchiveOpened(path, format) => return self.archive_opened(path, format),
            Event::ArchiveListed(path, listing, target) => {
                return self.archive_listed(&path, listing, target);
            }
            Event::Unpacked(path, done, next) => return self.unpacked(path, done, next),
            Event::Preview(path, ready) => return self.previewed(path, ready),
            Event::Video(path, frame, info) => return self.video(path, frame, info),
            Event::Disk(paths, lost) => return self.disk_changed(paths, lost),
            Event::Rechecked(path, state, outcome) => return self.rechecked(path, state, outcome),
            Event::Restored(Ok(buffer), state, stamp) => {
                return self.reloaded(buffer, state, stamp, true);
            }
            Event::Restored(Err(error), ..) => return self.fail(error),
            Event::Favicon(picture) => {
                self.painter.favicon(picture);
                return self.redraw();
            }
            Event::Filed(Ok(filed)) => return self.filed(filed),
            Event::Filed(Err(error)) => return self.refused(error),
            Event::Colored(path, colored) => return self.colored(path, colored),
            Event::Saved(saved) => {
                let failure = self.saved(saved);
                let failed = failure.is_some();
                let next = self.guard.saved(failure, self.is_dirty());
                self.follow(next, event_loop);
                self.close_saved(failed);
            }
        }
        self.redraw();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.session.chooser.close();
        if let Some(saver) = self.saver.take() {
            let _ = saver.join();
        }
        self.finish_tuning();
        if let Some(clipboard) = &mut self.clipboard
            && !clipboard.stop()
        {
            // Поток буфера обмена ещё работает с дисплеем: процесс завершается, не закрывая его.
            if let Some(error) = &self.error {
                eprintln!("pepe: {error}");
                log!("завершение с ошибкой: {error}");
            }
            log!("поток буфера обмена не остановился: процесс завершается без него");
            crate::log::flush();
            std::process::exit(self.error.is_some().into());
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.keep(welcome::Keep::Later);
        // Отложенная проверка состояния будит цикл один раз, когда выйдет её срок.
        let due = self
            .session
            .keep_due
            .then(|| self.session.kept_at + welcome::KEEP);
        let due = due.into_iter().chain(self.timers()).min();
        // Знак фоновой работы вращается, пока она идёт, что бы ни было на экране.
        self.busy.since = match self.busy.is_empty() {
            true => None,
            false => self.busy.since.or(Some(Instant::now())),
        };
        let spin = self.spin();
        if let (Some((frame, _)), Some(surface)) = (spin, &self.surface)
            && self.busy.spun != Some(frame)
        {
            surface.window().request_redraw();
        }
        let spin = spin.map(|(_, next)| next);
        // Анимация картинки: кадр сменился - нужен кадр окна; проснуться к следующей смене.
        let shown = self.shown_tab();
        let frame = shown.and_then(|editor| self.frame_now(editor.buffer().path()));
        if let (Some((frame, _)), Some(surface)) = (frame, &self.surface)
            && self.shown_frame != Some(frame)
        {
            surface.window().request_redraw();
        }
        let animation = frame.map(|(_, left)| Instant::now() + left);
        let spin = spin.into_iter().chain(animation).min();
        let now = Instant::now();
        // Время, с которого полоса прокрутки текста гаснет, если её не держит указатель.
        let text = self
            .shown_tab()
            .is_some_and(|editor| editor.buffer().is_supported());
        let fade = (self.scrolled.filter(|_| text))
            .filter(|_| !self.mouse.hovered && self.mouse.grabbed.is_none())
            .map(|at| at + BAR_HOLD);
        let drawn = self.caret_drawn();
        let shown = drawn && caret(self.focused, now - self.blinked);
        if let Some(surface) = &self.surface
            && (shown != self.caret || fade.is_some_and(|at| at <= now))
        {
            surface.window().request_redraw();
        }
        let blinked = (drawn && self.focused).then_some(self.blinked);
        let wake = wake(now, blinked, fade, spin.into_iter().chain(due).min());
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.session.touched |= event != WindowEvent::RedrawRequested;
        match event {
            WindowEvent::CloseRequested => {
                let next = self.guard.close(self.is_dirty());
                self.follow(next, event_loop);
                self.redraw();
            }
            WindowEvent::RedrawRequested => {
                let scrolling = self.drag_scroll(Instant::now());
                let rolling = self.tree_drag_scroll(Instant::now());
                let result = self.draw();
                self.fail_on(result, event_loop);
                // После кадра: элемент под указателем - по только что собранной карте, место
                // в тексте - по нарисованным строкам, папка броска - по прокрученному дереву.
                self.point();
                self.aim();
                self.drag();
                if rolling {
                    self.pull_tree();
                }
                if (scrolling || rolling)
                    && let Some(surface) = &self.surface
                {
                    surface.window().request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => self.wheel_event(delta, phase),
            WindowEvent::PinchGesture { delta, phase, .. } => self.pinch(delta, phase),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(event, event_loop);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.mouse.modifiers = modifiers.state();
                self.point_link();
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.blinked = Instant::now();
                if focused {
                    self.sync();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.mouse.pane_sizing {
                    self.pull_panes(position.x);
                }
                let Some(surface) = &self.surface else {
                    return;
                };
                let window = surface.window();
                if self.mouse.resizing {
                    let scale = scale(window, self.split);
                    let half = window.inner_size().width as f32 / scale / 2.0;
                    let width = paint::panel_width(position.x, scale);
                    self.split.panel = width.min(half).max(PANEL_MIN);
                    window.request_redraw();
                }
                if self.mouse.blame_sizing {
                    let scale = f64::from(scale(window, self.split));
                    let left = layout(window, self.split).blame.left as f64;
                    let width = (((position.x - left) / scale) as f32).clamp(BLAME_MIN, BLAME_MAX);
                    (self.split.blame_width, self.split.blame) = (width, width);
                    window.request_redraw();
                }
                // Граница предпросмотра Markdown идёт за указателем: от 15 до 85% места.
                if self.mouse.sizing {
                    let layout = layout(window, self.split);
                    let (left, right) = (
                        layout.pane.left as f64,
                        (layout.preview.left + layout.preview.width) as f64,
                    );
                    let share = ((right - position.x) / (right - left).max(1.0)) as f32;
                    self.split.share = share.clamp(0.15, 0.85);
                    window.request_redraw();
                }
                self.head_pull(position);
                self.mouse.window = position;
                self.point();
                self.pull_tab();
                self.pull_tree();
                if let Some(grip) = self.mouse.grabbed {
                    self.pull(grip);
                } else if !self.mouse.dragging {
                    self.hover(self.over_bar());
                    self.aim();
                    self.point_link();
                    self.point_problem();
                    self.linger();
                }
                self.peek_drag();
                self.input_pull();
                self.picture_pull();
                self.drag();
                // С этого кадра начинается автопрокрутка, даже если выделение не изменилось.
                if self.drag_speed() != (0.0, 0.0)
                    && let Some(surface) = &self.surface
                {
                    surface.window().request_redraw();
                }
            }
            // Композитор может снять захват указателя, не прислав отпускание кнопки.
            WindowEvent::CursorLeft { .. } => {
                // Указатель вне окна: после кадра под ним ничего нет.
                self.mouse.window = winit::dpi::PhysicalPosition::new(-1.0, -1.0);
                self.cancel_tab_drag();
                self.cancel_tree_drag();
                self.left_release();
                self.hover(false);
                // Подсветка гаснет, когда указатель ушёл из окна.
                if self.mouse.hot != paint::Target::Nothing {
                    (self.mouse.zone, self.mouse.hot) = (Zone::Pane, paint::Target::Nothing);
                    self.painter.hover(self.mouse.hot);
                    self.redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: button @ (MouseButton::Back | MouseButton::Forward),
                ..
            } => self.travel(button == MouseButton::Back),
            // Правая кнопка в другой панели отдаёт ей клавиши; меню вкладки или текста - уже в ней.
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.mouse.zone == Zone::Other => {
                self.refocus(event_loop);
                match self.mouse.zone {
                    Zone::Tabs => self.tab_menu(),
                    Zone::Pane if self.setup.shown.is_none() => self.open_menu(),
                    _ => {}
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.mouse.zone == Zone::Pane && self.setup.shown.is_none() => self.open_menu(),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.mouse.zone == Zone::Tabs => self.toggling(Self::tab_menu),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.mouse.zone == Zone::Panel => self.toggling(Self::tree_menu),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.toggling(|app| app.left_press(event_loop)),
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.left_release(),
            _ => {}
        }
    }
}

/// Что нужно для кадра другой панели, кроме её вкладок.
struct OtherPane {
    decor: paint::Decor,
    notice: Option<paint::Notice>,
    pill: Option<String>,
    bar: view::BarTexts,
    bytes: Option<u64>,
    frame: pdfview::Frame,
}

/// Рисует на холсте редактора `pane` вид файла `path` не с текстом: страницы PDF в рамке
/// `frame` или архив с карточкой (`bytes` - размер файла).
fn paint_views(
    painter: &mut Painter,
    pane: &mut Canvas,
    scale: f32,
    (views, path, bytes): (&view::Views, &Path, Option<u64>),
    frame: Option<pdfview::Frame>,
) {
    if let (Some(view), Some(frame)) = (view::pdf_of(views, path), frame) {
        let placed = view.pages(frame);
        let pages = paint::PdfPages {
            placed: &placed,
            drawn: &view.drawn,
            left: frame.left,
            width: frame.width,
            top: view.scroll.top() * frame.line as f64,
        };
        painter.pdf(pane, scale, pages);
        let thumbs = view.thumbs_placed(frame);
        let strip = paint::PdfStrip {
            placed: &thumbs,
            thumbs: &view.thumbs,
            left: frame.strip,
            width: frame.thumb,
            pad: frame.pad,
            top: view.strip.top() * frame.line as f64,
            current: view.current,
        };
        painter.pdf_strip(pane, scale, strip);
    }
    if let Some(view) = view::archive_of(views, path) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let (summary, button, notice) = (view.summary(bytes), view.button(), view.notice());
        let sheet = paint::ArchiveSheet {
            name: &name,
            summary: &summary,
            button: &button,
            busy: view.unpacking,
            entries: view.entries(),
            top: view.scroll.top(),
            notice: notice.as_ref(),
        };
        painter.archive(pane, scale, sheet);
    }
}

/// Событие колеса или тачпада вдоль оси строк при строке высотой `line` пикселей.
fn wheel_of(delta: MouseScrollDelta, phase: TouchPhase, line: f64) -> Wheel {
    match delta {
        MouseScrollDelta::LineDelta(_, along) => Wheel::Push(-f64::from(along) * WHEEL_LINES),
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => Wheel::Release,
        MouseScrollDelta::PixelDelta(pixels) => Wheel::Drag(-pixels.y * TOUCHPAD_SPEED / line),
    }
}

/// Сдвиг области просмотра размером `size` с началом `left`, после которого отрезок
/// от `start` до `end` виден целиком; отрезок длиннее области виден с начала.
fn reveal(start: f64, end: f64, left: f64, size: f64) -> f64 {
    if start < left {
        start - left
    } else if end > left + size {
        (end - size).min(start) - left
    } else {
        0.0
    }
}

/// Сдвиг области просмотра на `columns` символов от левого края `left` с остановкой на краях:
/// слева - начало строк, справа - `room`. Область, уже стоящая правее `room`, назад не дёргается.
fn slide(columns: f64, left: f64, room: f64) -> f64 {
    (left + columns).clamp(0.0, room.max(left)) - left
}

/// Время пробуждения цикла: следующая смена фазы мигания курсора, мигающего с `blinked`,
/// начало угасания полосы прокрутки `fade` и ближайший срок `other`. Наступившее время
/// мигания и угасания не ставится: если кадры не идут, цикл крутился бы без остановки.
fn wake(
    now: Instant,
    blinked: Option<Instant>,
    fade: Option<Instant>,
    other: Option<Instant>,
) -> Option<Instant> {
    let blink = blinked.map(|blinked| {
        let phases = (now - blinked).as_millis() / BLINK.as_millis() + 1;

        blinked + BLINK * phases as u32
    });

    blink
        .into_iter()
        .chain(fade.filter(|&at| at > now))
        .chain(other)
        .min()
}

/// Виден ли курсор спустя `elapsed` после последнего действия с ним:
/// в окне без фокуса он не мигает.
fn caret(focused: bool, elapsed: Duration) -> bool {
    !focused || (elapsed.as_millis() / BLINK.as_millis()).is_multiple_of(2)
}

/// Видимость полосы прокрутки от 0 до 255: полная, пока её держит указатель (`held`)
/// и `BAR_HOLD` после прокрутки, затем гаснет за `BAR_FADE`; `idle` - время с прокрутки.
fn bar_alpha(held: bool, idle: Option<Duration>) -> u32 {
    match idle {
        _ if held => 255,
        None => 0,
        Some(idle) => {
            let faded = idle.saturating_sub(BAR_HOLD).as_secs_f64() / BAR_FADE.as_secs_f64();

            (255.0 * (1.0 - faded.min(1.0))) as u32
        }
    }
}

/// Высота области текста в окне, в пикселях, включая неполную нижнюю строку: по ней можно
/// кликнуть, и автопрокрутка с неё не начинается.
fn text_height(window: &Window, split: Split) -> f64 {
    pane(window, split).height as f64
}

/// Масштаб интерфейса: масштаб окна, умноженный на размер шрифта из настроек.
fn scale(window: &Window, split: Split) -> f32 {
    window.scale_factor() as f32 * split.zoom
}

fn layout(window: &Window, split: Split) -> paint::Layout {
    let size = window.inner_size();

    let layout = paint::layout(
        size.width as usize,
        size.height as usize,
        scale(window, split),
        split.panel,
        split.project,
        split.tab_rows,
        split.blame,
        if split.preview { split.share } else { 0.0 },
        split.halves,
    );

    let layout = match split.island {
        true => layout.with_island(scale(window, split)),
        false => layout,
    };
    match split.viewer {
        true => layout.with_view_bar(scale(window, split)),
        false => layout,
    }
}

/// Раскладка другой панели редактора: её вкладки, лист и текст; без неё - `None`.
fn other_layout(window: &Window, split: Split) -> Option<paint::Layout> {
    let halves = split.halves?;
    let size = window.inner_size();
    let scale = scale(window, split);
    let layout = paint::layout(
        size.width as usize,
        size.height as usize,
        scale,
        split.panel,
        split.project,
        split.other_rows,
        0.0,
        0.0,
        Some(paint::Halves {
            right: !halves.right,
            ..halves
        }),
    );

    Some(match split.other_viewer {
        true => layout.with_view_bar(scale),
        false => layout,
    })
}

/// Редактор в окне: всё правее панели файлов и ниже вкладок.
fn pane(window: &Window, split: Split) -> Area {
    layout(window, split).pane
}

/// Число строк текста, целиком помещающихся в окно.
fn rows(window: &Window, split: Split) -> usize {
    paint::page(pane(window, split).height, scale(window, split))
}

/// Сдвиг области просмотра из `rows` строк с верхом `top`: на `glide` строк, но не дальше
/// границ файла (последняя строка - `last`), и ещё настолько, чтобы строка `line` была видна
/// целиком.
fn follow_cursor(line: f64, top: f64, last: f64, rows: f64, glide: f64) -> f64 {
    let target = (top + glide).clamp(0.0, last);
    let reveal = if line < target {
        line - target
    } else if line + 1.0 > target + rows {
        line + 1.0 - rows - target
    } else {
        0.0
    };

    target + reveal - top
}

/// Открывает окно с проектом: `path` - его каталог либо файл, тогда проект - каталог файла.
/// Без пути окно открывается со стартовым экраном. `base` - ревизия git, от которой окно
/// показывает изменения.
pub fn run(path: Option<PathBuf>, base: Option<String>, label: Option<String>) -> Outcome {
    let (root, file) = match path {
        Some(path) => {
            let path =
                fs::canonicalize(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            match path.parent() {
                Some(parent) if !path.is_dir() => (Some(parent.to_owned()), Some(path)),
                _ => (Some(path), None),
            }
        }
        // Запуск без пути открывает проект, с которым работали последним.
        None => (welcome::last(), None),
    };
    // Настройки читаются до создания окна: первый кадр рисуется уже в выбранной теме.
    let (settings, problems) = settings::load();
    for problem in &problems {
        log!("{problem}");
    }
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let mut app = App::new(
        settings,
        Proxy::new(move |event| proxy.send_event(event).map_err(|_| Closed)),
    );
    app.review.base = base;
    app.review.label = label;
    app.notice = problems.into_iter().next();
    if let Some(root) = root {
        app.open_project(root);
        app.review(false);
    }
    app.recall();
    if let Some(file) = file {
        app.open_file(file);
    }
    event_loop.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Окно без дисплея: события фоновых потоков приходят в возвращённую очередь.
    pub(super) fn headless() -> (App, std::sync::mpsc::Receiver<Event>) {
        let (sender, events) = std::sync::mpsc::channel();
        let proxy = Proxy::new(move |event| sender.send(event).map_err(|_| Closed));

        (App::new(settings::Settings::default(), proxy), events)
    }

    /// Окно без дисплея с вкладкой файла `name` с текстом `text`.
    pub(super) fn with_tab(name: &str, text: &str) -> (App, std::sync::mpsc::Receiver<Event>) {
        let dir = crate::util::TempDir::new("app");
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        let (mut app, events) = headless();
        app.tabs.push(Editor::new(buffer));

        (app, events)
    }

    pub(super) fn text(app: &App) -> String {
        let buffer = app.tabs[app.active].buffer();
        (0..buffer.line_count())
            .map(|line| buffer.line(line, 0..buffer.line_len(line)).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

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

    #[test]
    fn project_switch_forgets_search_and_files() {
        let (mut app, _events) = headless();
        let (old, new) = (PathBuf::from("/old"), PathBuf::from("/new"));
        app.tree = Tree::new(old.clone());
        app.files(&old, vec!["a.php".into()], false);
        assert_eq!(app.find.files.len(), 1);
        app.find.listing = true;
        let start = Cursor { line: 0, column: 0 };
        app.find.peek_at = Some((old.join("a.php"), start, start));
        let ranked = app.find.ranked;
        app.find.forget_project();
        app.tree = Tree::new(new.clone());
        assert!(app.find.files.is_empty() && app.find.hits.is_empty());
        assert!(!app.find.listing && app.find.peek_at.is_none());
        assert!(app.find.ranked > ranked);
        // Список прежнего проекта, дочитанный после смены, отбрасывается.
        app.files(&old, vec!["a.php".into()], false);
        assert!(app.find.files.is_empty());
        app.files(&new, vec!["b.php".into()], false);
        assert_eq!(*app.find.files, ["b.php"]);
    }

    #[test]
    fn follow_scrolls_only_as_far_as_the_line_needs() {
        let reveal = |line, top| follow_cursor(line, top, 100.0, 20.0, 0.0);

        assert_eq!(reveal(5.0, 10.0), -5.0);
        assert_eq!(reveal(10.0, 10.0), 0.0);
        assert_eq!(reveal(29.0, 10.0), 0.0);
        assert_eq!(reveal(30.0, 10.0), 1.0);
        assert_eq!(reveal(10.0, 10.5), -0.5);
        assert_eq!(reveal(30.0, 10.5), 0.5);
    }

    #[test]
    fn preview_is_parsed_only_when_shown() {
        let (mut app, _events) = with_tab("shown.md", "# a");
        let path = app.tabs[0].buffer().path().to_owned();
        app.preview_shown = false;
        app.text_changed(0);
        assert!(
            app.known
                .get(&path)
                .is_none_or(|parsed| parsed.preview_asked.is_none())
        );
        app.preview_shown = true;
        app.ask_preview();
        let revision = app.tabs[0].buffer().revision();
        assert_eq!(app.known[&path].preview_asked, Some(revision));
    }

    #[test]
    fn caret_blinks_only_where_it_is_drawn() {
        let (mut app, _events) = with_tab("blink.txt", "x");
        assert!(app.caret_drawn());
        app.setup.shown = Some((0, 0));
        assert!(!app.caret_drawn());
        app.setup.shown = None;
        app.find.prompt = Some(Prompt::new(Ask::Grep, String::new()));
        assert!(app.grepping() && !app.caret_drawn());
        let now = Instant::now();
        let later = now + Duration::from_secs(5);
        assert_eq!(wake(now, None, None, Some(later)), Some(later));
        assert_eq!(wake(now, None, Some(now), None), None);
        assert_eq!(wake(now, Some(now), None, Some(later)), Some(now + BLINK));
    }

    #[test]
    fn caret_blinks_only_in_a_focused_window() {
        assert!(caret(true, Duration::ZERO));
        assert!(caret(true, BLINK - Duration::from_millis(1)));
        assert!(!caret(true, BLINK));
        assert!(caret(true, BLINK * 2));
        assert!(caret(false, BLINK));
    }

    #[test]
    fn bar_is_shown_while_held_and_fades_after_the_scroll() {
        assert_eq!(bar_alpha(false, None), 0);
        assert_eq!(bar_alpha(true, None), 255);
        assert_eq!(bar_alpha(true, Some(BAR_HOLD * 9)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD)), 255);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE / 2)), 127);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD + BAR_FADE)), 0);
        assert_eq!(bar_alpha(false, Some(BAR_HOLD * 9)), 0);
    }

    #[test]
    fn view_slides_only_as_far_as_the_longest_line_and_the_cursor_need() {
        assert_eq!(slide(5.0, 0.0, 100.0), 5.0);
        assert_eq!(slide(-5.0, 2.0, 100.0), -2.0);
        assert_eq!(slide(50.0, 80.0, 100.0), 20.0);
        // Строки короче окна: вправо некуда.
        assert_eq!(slide(5.0, 0.0, -30.0), 0.0);
        // Область уже правее конца строк (её привёл туда курсор): вправо нельзя, влево можно.
        assert_eq!(slide(5.0, 120.0, 100.0), 0.0);
        assert_eq!(slide(-5.0, 120.0, 100.0), -5.0);

        assert_eq!(reveal(3.0, 4.0, 10.0, 80.0), -7.0);
        assert_eq!(reveal(10.0, 11.0, 10.0, 80.0), 0.0);
        assert_eq!(reveal(89.0, 90.0, 10.0, 80.0), 0.0);
        assert_eq!(reveal(90.0, 91.0, 10.0, 80.0), 1.0);
        assert_eq!(reveal(0.0, 1.0, 10.5, 80.0), -10.5);
        // Вкладка шире полосы: видно её начало.
        assert_eq!(reveal(100.0, 300.0, 0.0, 150.0), 100.0);
    }

    #[test]
    fn follow_keeps_the_line_in_place_when_a_page_turns() {
        // Курсор и область просмотра сдвинулись на страницу: докручивать нечего.
        assert_eq!(follow_cursor(35.0, 10.0, 100.0, 20.0, 20.0), 20.0);
        // Курсор был за окном: доезд приводит к нему.
        assert_eq!(follow_cursor(80.0, 10.0, 100.0, 20.0, 20.0), 51.0);
    }

    #[test]
    fn follow_stops_the_page_at_the_file_edges() {
        assert_eq!(follow_cursor(100.0, 95.0, 100.0, 20.0, 20.0), 5.0);
        assert_eq!(follow_cursor(0.0, 2.0, 100.0, 20.0, -20.0), -2.0);
        // Область просмотра в конце файла, курсор далеко выше: страница вниз приводит к курсору.
        assert_eq!(follow_cursor(55.0, 999.0, 999.0, 45.0, 45.0), -944.0);
        // Область просмотра в начале файла, курсор далеко ниже: страница вверх приводит к курсору.
        assert_eq!(follow_cursor(455.0, 10.0, 999.0, 45.0, -45.0), 401.0);
    }
}
