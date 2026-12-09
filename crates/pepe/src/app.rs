//! Окно и цикл событий: состояние приложения, события фоновых потоков и их разбор по модулям,
//! события окна, сроки пробуждения, запуск.

use std::{
    collections::HashMap,
    error::Error,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Cursor, Editor, Entry, Tree};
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
    chat::chats,
    chrome::{busy, menu, modal, settings, settings_dialog, status, toggle_buttons},
    editor::{
        frame, jump, layout, panes, pointer,
        scroll::{Scroller, TOUCHPAD_SPEED, WHEEL_LINES, Wheel},
        text_analysis,
    },
    files::{
        disk_changes, file_ops,
        save::{self, Stamp},
        save_and_close,
    },
    infra::{clipboard::Clipboard, proxy::Closed},
    lang::{
        checks, code_nav, completion, hover, problems,
        syntax::{self, Request},
    },
    lsp::language_servers,
    paint::{self, Painter, Zone},
    project::{self, session},
    search::{project_search, prompt},
    vcs::{self, git::Blames},
    viewers::{self, picture::Picture},
};
use file_ops::Filed;
use frame::{BAR_HOLD, caret};
use layout::{Split, layout, scale};
use prompt::Hit;
use save_and_close::{Guard, Next};
use status::Work;

/// Пустое поле ввода.
pub(crate) const EMPTY: paint::Input = paint::Input {
    text: "",
    caret: Some(0),
    selection: None,
};
/// Время, которое мигающий курсор виден и на которое затем скрыт.
pub(crate) const BLINK: Duration = Duration::from_millis(530);
/// Ширина панели файлов при запуске и наименьшая, до которой её можно сузить.
pub(crate) const PANEL_WIDTH: f32 = 272.0;
const PANEL_MIN: f32 = 120.0;
/// Ширина колонки авторов строк в пикселях до масштабирования.
const BLAME: f32 = 160.0;
/// Пределы ширины колонки авторов, которую тянут мышью.
const BLAME_MIN: f32 = 80.0;
const BLAME_MAX: f32 = 600.0;

pub(crate) type Outcome = Result<(), Box<dyn Error>>;
/// Файл, состояние текста, курсор и выделение: место, в которое просили вставить текст.
pub(crate) type Place = (PathBuf, u64, Cursor, Option<(Cursor, Cursor)>);

/// Кто просил вставку из буфера обмена.
#[derive(Debug, PartialEq)]
pub(crate) enum Pasting {
    /// Редактор: место, куда легла бы вставка.
    Editor(Place),
    /// Строка ввода с этим номером.
    Prompt(u64),
}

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
    /// Вхождения поиска в показанном файле: номер запроса, строка и столбцы начала и конца.
    Found(u64, Vec<(usize, usize, usize)>),
    /// Файлы проекта, подходящие к набранному: номер запроса и пути от корня, лучшие первыми.
    Ranked(u64, Vec<String>),
    /// Строки кода мест всплывающего списка: номер списка и строки.
    PlaceLines(u64, Vec<menu::PlaceLine>),
    /// Строки, найденные поиском по проекту: номер запроса, строки, есть ли их больше и
    /// близкое имя из проекта, если не нашлось ничего.
    Grepped(u64, Vec<project_search::Line>, bool, Option<String>),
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

pub(crate) struct App {
    /// История переходов и место, на которое встанет курсор открываемого файла.
    pub(crate) history: jump::History,
    /// Чаты Claude: работающие процессы и запросы разрешений.
    pub(crate) talk: chats::Talk,
    /// Переходы к определениям: ссылка под указателем с Ctrl, интерфейсы, место списка мест.
    pub(crate) defs: code_nav::Defs,
    /// Строка ввода и списки поиска: файлы проекта, найденное в файле и по проекту, предпросмотр.
    pub(crate) find: prompt::Finder,
    /// Мышь: где указатель, над чем, что тянут и прошлые нажатия.
    pub(crate) mouse: pointer::Mouse,
    /// Языковые серверы: запущенные, готовые и готовящиеся команды, ход индексации, отложенный
    /// вопрос.
    pub(crate) lsp: language_servers::Servers,
    /// Действия с файлами: что создаётся или удаляется, отметки диска, вопросы о переменах на
    /// диске.
    pub(crate) file_ops: file_ops::FileOps,
    /// Сеанс: чтение и запись сохранённого, недавние проекты и выбор проекта.
    pub(crate) session: session::Session,
    /// Просмотр ветки и сведения git: ревизия сравнения, файлы просмотра, ветки, авторы строк.
    pub(crate) review: vcs::Vcs,
    /// Замечания: от серверов и своих проверок, сведённые, подчёркнутые, и очередь проверок.
    pub(crate) checks: checks::Checks,
    pub(crate) problems: problems::Problems,
    /// Кэш фраз дополнения.
    pub(crate) phrasing: completion::Phrasing,
    /// Подсказка у слова под указателем: когда показать, что показано и кэш ответов.
    pub(crate) hint: hover::Hint,
    /// Когда нужен кадр с подсказкой под указателем, ждущей своей задержки.
    pub(crate) tip_due: Option<Instant>,
    /// Фоновая работа и знак её хода.
    pub(crate) busy: busy::Busy,
    pub(crate) painter: Painter,
    /// Стоит раньше окна: поток буфера обмена останавливается до закрытия дисплея и при панике.
    pub(crate) clipboard: Option<Clipboard>,
    /// Кто ждёт ответа на запрос вставки: запросы идут по одному.
    pub(crate) pasting: Option<Pasting>,
    /// Строка, скопированная Ctrl+C или вырезанная Ctrl+X без выделения: такой же текст
    /// вставляется целой строкой над строкой курсора.
    pub(crate) line_copy: Option<String>,
    /// Сообщение о буфере обмена в строке статуса до следующего действия.
    pub(crate) notice: Option<String>,
    /// Вид сообщения `notice`.
    pub(crate) tone: paint::Tone,
    /// Очередь потока подсветки синтаксиса; `None`, когда поток остановился.
    pub(crate) syntax: Option<Sender<Request>>,
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    pub(crate) known: HashMap<PathBuf, text_analysis::Known>,
    /// Очередь потока разбора для предпросмотра справа.
    pub(crate) preview_queue: Option<Sender<pepe_core::Snapshot>>,
    /// Настройки, которые сейчас действуют.
    pub(crate) settings: settings::Settings,
    /// Всплывающий список в редакторе: меню по правой кнопке или выбор из нескольких мест.
    pub(crate) menu: Option<menu::Menu>,
    /// Предпросмотр справа (Markdown, таблица) включён: Ctrl+Shift+V.
    pub(crate) preview_shown: bool,
    /// Слежка за каталогами проекта и вкладок.
    pub(crate) watcher: Option<crate::platform::Watcher>,
    /// Экран настроек и запись файла настроек.
    pub(crate) setup: settings_dialog::Setup,
    /// Вкладки с видом вместо текста: картинка, PDF, архив.
    pub(crate) views: viewers::Views,
    /// Нарисованный кадр анимации картинки.
    pub(crate) shown_frame: Option<usize>,
    pub(crate) surface: Option<Surface<OwnedDisplayHandle, Window>>,
    /// Открытые файлы в порядке вкладок и номер показанного; вкладки левой панели - первыми.
    pub(crate) tabs: Vec<Editor>,
    pub(crate) active: usize,
    /// Две панели редактора: где кончается левая, что показано в другой.
    pub(crate) panes: panes::Panes,
    /// Нажимаемое место, открывшее то, что открыто сейчас: повторное нажатие закрывает.
    pub(crate) opener: Option<(toggle_buttons::Source, toggle_buttons::Opened)>,
    /// Скрытые виды мест списка использований: помнятся до закрытия редактора.
    pub(crate) usages_hidden: u8,
    /// Дерево файлов проекта; с пустым корнем проект не открыт и показан стартовый экран.
    pub(crate) tree: Tree,
    pub(crate) split: Split,
    /// Ширина, с которой спрятанная панель покажется снова.
    pub(crate) kept: f32,
    /// Клавиши принимает панель файлов, а не редактор.
    pub(crate) browsing: bool,
    /// Верхний видимый ряд вкладок.
    pub(crate) tab_top: usize,
    /// Путь пальцев над вкладками, ещё не набравший на ряд.
    pub(crate) tabs_drag: f64,
    pub(crate) scroller: Scroller,
    /// Доезд горизонтальной прокрутки колесом, в символах.
    pub(crate) sideways: Scroller,
    /// Показанная вкладка другой панели, которую листают доезды `scroller` и `sideways`;
    /// `None` - вкладка с клавишами.
    pub(crate) rolled: Option<usize>,
    /// Доезд и инерция прокрутки дерева файлов.
    pub(crate) tree_glide: Scroller,
    /// Верх области просмотра в прошлом кадре: по его смене замечается прокрутка.
    pub(crate) shown: f64,
    /// Время последней прокрутки или ухода указателя с полосы прокрутки; `None`, когда она погасла.
    pub(crate) scrolled: Option<Instant>,
    pub(crate) focused: bool,
    /// Время последнего действия с курсором: от него отсчитывается мигание.
    pub(crate) blinked: Instant,
    /// Виден ли курсор по расчёту последнего кадра.
    pub(crate) caret: bool,
    pub(crate) guard: Guard,
    /// Модальное окошко окна: несохранённые правки, удаление в корзину.
    pub(crate) modal: Option<modal::Modal>,
    /// Сдвиг окошка (модального или вопроса о файле) от места посреди, пока оно открыто.
    pub(crate) dialog_shift: (f32, f32),
    /// Вкладки во время протяжки: сдвиги соседей и призрак.
    pub(crate) tab_glide: panes::TabGlide,
    /// Поток, пишущий файл.
    pub(crate) saver: Option<JoinHandle<()>>,
    pub(crate) proxy: Proxy,
    pub(crate) error: Option<Box<dyn Error>>,
    /// Паники обработчиков событий подряд.
    pub(crate) fuse: crate::infra::guard::Fuse,
    /// Каталог восстановления всех проектов: аварийное сохранение.
    pub(crate) rescue_home: Option<PathBuf>,
    /// Восстановленный текст файлов, ждущих своей вкладки.
    pub(crate) rescued: HashMap<PathBuf, String>,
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
            tip_due: None,
            phrasing: Default::default(),
            busy: Default::default(),
            painter: Painter::new(),
            clipboard: None,
            pasting: None,
            line_copy: None,
            notice: None,
            tone: paint::Tone::Plain,
            syntax: Some(syntax::start(proxy.map(|(path, revision, colored)| {
                Event::Colored(path, revision, colored)
            }))),
            views: HashMap::new(),
            shown_frame: None,
            known: HashMap::new(),
            preview_queue: None,
            settings: settings.clone(),
            setup: settings_dialog::Setup::default(),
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
            rolled: None,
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
            fuse: Default::default(),
            rescue_home: crate::platform::state().map(|state| state.join("recovery")),
            rescued: HashMap::new(),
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
        let kept = crate::platform::state()
            .and_then(|state| fs::read_to_string(state.join("window")).ok());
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
        match crate::platform::Watcher::start(proxy) {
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
        crate::infra::guard::spawn("значок окна", move || {
            let path = format!("icons/hicolor/{size}x{size}/apps/pepe.png");
            let path = crate::platform::data_home().map(|data| data.join(path));
            // Без установленного значка заголовок остаётся без него.
            if let Some(Ok(picture)) = path.map(|path| crate::viewers::picture::open(&path)) {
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

    /// Срабатывают наступившие сроки (проверка после набора, правка языковому серверу, подсказка
    /// о слове, подсказка под указателем); возвращает ближайший оставшийся: к нему цикл событий проснётся.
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
        if self.tip_due.is_some_and(|at| at <= now) {
            self.tip_due = None;
            self.redraw();
        }
        let told = self.settle_servers(now);
        let unfold = self.unfold_due(now);
        let hint = self.told_due(now);

        (self.hint.linger_at.into_iter())
            .chain(hint)
            .chain(check)
            .chain(told)
            .chain(self.find.grep.due)
            .chain(self.talk.retext_at)
            .chain(unfold)
            .chain(self.tip_due)
            .min()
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

    /// Событие колеса или тачпада в строках при нынешнем масштабе.
    pub(crate) fn wheel(&self, delta: MouseScrollDelta, phase: TouchPhase) -> Wheel {
        wheel_of(delta, phase, self.line_px())
    }

    /// Высота строки кода в пикселях при нынешнем масштабе; окна ещё нет - 20.
    pub(crate) fn line_px(&self) -> f64 {
        self.pane_frame()
            .map_or(20.0, |(_, scale)| paint::line_height(scale) as f64)
    }

    /// Выполняет решение `Guard`: пишет файлы с несохранёнными правками в фоновом потоке
    /// или закрывает окно.
    pub(crate) fn follow(&mut self, next: Next, event_loop: &ActiveEventLoop) {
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
                self.keep(session::Keep::Exit);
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
    pub(crate) fn begin(&mut self, work: Work) {
        self.busy.start(work);
        self.redraw();
    }

    /// Показывает сообщение в строке статуса до следующего действия и пишет его в лог.
    pub(crate) fn say(&mut self, notice: String) {
        self.notify(notice, paint::Tone::Plain);
    }

    /// Сообщает об отказе или ошибке: красным со значком.
    pub(crate) fn fail(&mut self, notice: String) {
        self.notify(notice, paint::Tone::Error);
    }

    /// Сообщает о сделанном: с галочкой.
    pub(crate) fn done(&mut self, notice: String) {
        self.notify(notice, paint::Tone::Done);
    }

    fn notify(&mut self, notice: String, tone: paint::Tone) {
        log!("сообщение: {notice}");
        (self.notice, self.tone) = (Some(notice), tone);
        self.redraw();
    }

    pub(crate) fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.tabs.iter().any(Editor::is_dirty)
    }

    pub(crate) fn fail_on(&mut self, result: Outcome, event_loop: &ActiveEventLoop) {
        if let Err(error) = result {
            self.error.get_or_insert(error);
            event_loop.exit();
        }
    }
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
        Event::Video(..) => Some(Work::Framing),
        Event::Found(..) | Event::Files(..) | Event::Chats(_) => Some(Work::Searching),
        Event::Filed(Ok(file_ops::Filed::Carried { copy: true, .. })) => Some(Work::Copying),
        Event::Filed(Ok(file_ops::Filed::Carried { copy: false, .. })) => Some(Work::Moving),
        _ => None,
    }
}

/// Каждая точка входа цикла событий - через границу паник `bounded`.
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.bounded(event_loop, |app| {
            let result = app.open(event_loop);
            app.fail_on(result, event_loop);
        });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        self.bounded(event_loop, |app| app.on_user_event(event_loop, event));
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.bounded(event_loop, |app| app.on_exiting());
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.bounded(event_loop, |app| app.on_about_to_wait(event_loop));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.bounded(event_loop, |app| app.on_window_event(event_loop, event));
    }
}

impl App {
    /// Граница паник цикла событий: `handle` - обработка события. Паника пропускает событие:
    /// контекст - в журнал, правки - в аварийное сохранение, в строку статуса - сообщение
    /// `guard::NOTICE`, работа идёт дальше; третья за 10 с - выход.
    fn bounded(&mut self, event_loop: &ActiveEventLoop, handle: impl FnOnce(&mut App)) {
        if !self.boundary(handle) {
            event_loop.exit();
        }
    }

    /// См. `bounded`; `false` - сработал предохранитель, пора выходить.
    pub(crate) fn boundary(&mut self, handle: impl FnOnce(&mut App)) -> bool {
        if crate::infra::guard::catch(|| handle(self)).is_some() {
            return true;
        }
        let file = self
            .shown_tab()
            .map(|editor| editor.buffer().path().to_owned());
        log!(
            "событие пропущено: проект {}, файл {}",
            self.tree.root().display(),
            file.map_or("нет".into(), |file| file.display().to_string())
        );
        // Паника внутри спасения не мешает остальному.
        crate::infra::guard::catch(|| self.rescue());
        if self.fuse.trip(Instant::now()) {
            log!("три паники за 10 с: выход");
            self.error.get_or_insert_with(|| {
                "три внутренние ошибки подряд: подробности в журнале".into()
            });
            return false;
        }
        self.fail(crate::infra::guard::NOTICE.into());

        true
    }

    fn on_user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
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
                let Some(unread) = self.tree.list(&dir, entries) else {
                    return;
                };
                for dir in unread {
                    self.list(dir, true);
                }
                // Показанный каталог отслеживается: его изменения сразу попадают в дерево.
                self.watch(&dir);
                self.unfold();
                // Строк могло стать меньше, чем над областью просмотра дерева.
                self.tree_glide.stop();
                self.tree.scroll(0.0, self.tree_page());
                self.seek_in_tree();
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
            Event::Colored(path, revision, colored) => {
                return self.colored(path, revision, colored);
            }
            Event::Rescued(root, found) => return self.rescued_found(&root, found),
            Event::Fallen(thread) => {
                log!("паника фонового потока {thread}");
                return self.fail(crate::infra::guard::NOTICE.into());
            }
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

    fn on_exiting(&mut self) {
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
            crate::infra::log::flush();
            std::process::exit(self.error.is_some().into());
        }
    }

    fn on_about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.keep(session::Keep::Later);
        // Отложенная проверка состояния будит цикл один раз, когда выйдет её срок.
        let due = self
            .session
            .keep_due
            .then(|| self.session.kept_at + session::KEEP);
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

    fn on_window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        self.session.touched |= event != WindowEvent::RedrawRequested;
        // Нажатие клавиши или кнопки и колесо гасят подсказку о переходе.
        let pressed = match &event {
            WindowEvent::KeyboardInput { event, .. } => event.state == ElementState::Pressed,
            WindowEvent::MouseInput { state, .. } => *state == ElementState::Pressed,
            WindowEvent::MouseWheel { .. } => true,
            _ => false,
        };
        if pressed {
            self.hush();
        }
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
                self.hush_moved();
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
                if self.mouse.zone != Zone::Other {
                    self.right_press();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => self.right_press(),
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

/// Событие колеса или тачпада вдоль оси строк при строке высотой `line` пикселей.
pub(crate) fn wheel_of(delta: MouseScrollDelta, phase: TouchPhase, line: f64) -> Wheel {
    match delta {
        MouseScrollDelta::LineDelta(_, along) => Wheel::Push(-f64::from(along) * WHEEL_LINES),
        MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => Wheel::Release,
        MouseScrollDelta::PixelDelta(pixels) => Wheel::Drag(-pixels.y * TOUCHPAD_SPEED / line),
    }
}

/// Время пробуждения цикла: следующая смена фазы мигания курсора, мигающего с `blinked`,
/// начало угасания полосы прокрутки `fade` и ближайший срок `other`. Наступившее время
/// мигания и угасания не ставится: если кадры не идут, цикл крутился бы без остановки.
pub(crate) fn wake(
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
        None => (project::last(), None),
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
        app.switch_project(root);
        app.review(false);
    }
    crate::infra::guard::report_to(app.proxy.map(Event::Fallen));
    app.recall();
    if let Some(file) = file {
        app.open_file(file);
    }
    event_loop.run_app(&mut app)?;

    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Окно без дисплея: события фоновых потоков приходят в возвращённую очередь.
    pub(crate) fn headless() -> (App, std::sync::mpsc::Receiver<Event>) {
        let (sender, events) = std::sync::mpsc::channel();
        let proxy = Proxy::new(move |event| sender.send(event).map_err(|_| Closed));

        (App::new(settings::Settings::default(), proxy), events)
    }

    /// Окно без дисплея с вкладкой файла `name` с текстом `text`.
    pub(crate) fn with_tab(name: &str, text: &str) -> (App, std::sync::mpsc::Receiver<Event>) {
        let dir = crate::infra::util::TempDir::new("app");
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        let buffer = Buffer::open(&path).unwrap();
        let (mut app, events) = headless();
        app.tabs.push(Editor::new(buffer));

        (app, events)
    }

    pub(crate) fn text(app: &App) -> String {
        let buffer = app.tabs[app.active].buffer();
        (0..buffer.line_count())
            .map(|line| buffer.line(line, 0..buffer.line_len(line)).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn boundary_skips_a_panicking_event_and_the_third_in_a_row_exits() {
        let (mut app, _events) = headless();
        assert!(app.boundary(|app| app.say("событие".into())));
        assert_eq!(app.notice.as_deref(), Some("событие"));
        assert!(app.boundary(|_| panic!("первая")));
        assert_eq!(app.notice.as_deref(), Some(crate::infra::guard::NOTICE));
        // Редактор работает дальше: следующее событие обрабатывается.
        assert!(app.boundary(|app| app.say("дальше".into())));
        assert_eq!(app.notice.as_deref(), Some("дальше"));
        assert!(app.boundary(|_| panic!("вторая")));
        assert!(app.error.is_none());
        assert!(!app.boundary(|_| panic!("третья")));
        assert!(app.error.is_some());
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
}
