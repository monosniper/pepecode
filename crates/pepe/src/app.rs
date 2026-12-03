use std::{
    collections::{HashMap, HashSet, VecDeque},
    error::Error,
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use pepe_core::{Buffer, Command, Cursor, Editor, Entry, Snapshot, Tree};
use softbuffer::{Context, Surface};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    keyboard::ModifiersState,
    platform::wayland::WindowAttributesExtWayland,
    raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
    window::{CursorIcon, ResizeDirection, Window, WindowId},
};

use crate::{
    clipboard::Clipboard,
    dialog::Chooser,
    git::Blame,
    paint::{self, Area, Canvas, Painter},
    picture::Picture,
    preview::Preview,
    save,
    scroll::{self, List, Scroller, TOUCHPAD_SPEED, WHEEL_LINES, Wheel},
    settings,
    syntax::{self, Language, Request},
};

mod archives;
mod checks;
mod complete;
mod defs;
mod disk;
mod files;
mod grep;
mod guard;
mod info;
mod input;
mod keys;
mod menu;
mod pdfview;
mod pointer;
mod problems;
mod project;
mod prompt;
mod servers;
mod setup;
mod talk;
mod vcs;
mod view;
mod welcome;
mod zoom;

use files::Filed;
use guard::{Guard, Next};
use prompt::{Ask, Hit, Prompt};

/// Пустое поле ввода.
const EMPTY: paint::Input = paint::Input {
    text: "",
    caret: 0,
    selection: None,
};
/// Время, которое мигающий курсор виден и на которое затем скрыт.
const BLINK: Duration = Duration::from_millis(530);
/// Время после прокрутки, которое полоса прокрутки видна целиком, и время, за которое она гаснет.
const BAR_HOLD: Duration = Duration::from_secs(1);
const BAR_FADE: Duration = Duration::from_millis(200);
/// Ширина панели файлов при запуске и наименьшая, до которой её можно сузить.
const PANEL_WIDTH: f32 = 260.0;
const PANEL_MIN: f32 = 120.0;
/// Фоновая работа: пока она идёт, её подпись - в строке статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Work {
    Opening,
    Listing,
    Saving,
    Choosing,
    Searching,
    Tuning,
    Chatting,
    Branching,
    Viewing,
    Switching,
    Connecting,
    Defining,
    Providing,
    Indexing,
    Referencing,
}

impl Work {
    pub(super) fn label(self) -> &'static str {
        match self {
            Work::Opening => "открываю файл",
            Work::Listing => "читаю каталог",
            Work::Saving => "сохраняю",
            Work::Choosing => "жду выбора папки",
            Work::Searching => "ищу",
            Work::Tuning => "записываю настройки",
            Work::Chatting => "Claude работает",
            Work::Branching => "обновляю ветки",
            Work::Viewing => "загружаю с сервера",
            Work::Switching => "переключаю ветку",
            Work::Connecting => "проверяю подключения",
            Work::Defining => "спрашиваю языковой сервер",
            Work::Providing => "готовлю языковой сервер",
            Work::Indexing => "языковой сервер индексирует проект",
            Work::Referencing => "строится индекс использований",
        }
    }
}

/// Кадры знака фоновой работы и время одного кадра.
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
const SPIN: Duration = Duration::from_millis(120);
/// Ширина колонки авторов строк в пикселях до масштабирования.
const BLAME: f32 = 190.0;

type Outcome = Result<(), Box<dyn Error>>;
/// Файл, состояние текста, курсор и выделение: место, в которое просили вставить текст.
type Place = (PathBuf, u64, Cursor, Option<(Cursor, Cursor)>);

/// То, от чего зависит раскладка окна.
#[derive(Clone, Copy)]
struct Split {
    /// Ширина панели файлов в пикселях до масштабирования; ноль - панель спрятана.
    panel: f32,
    /// Число рядов вкладок на экране, по расчёту последнего кадра.
    tab_rows: usize,
    /// Во сколько раз интерфейс крупнее исходного: из размера шрифта в настройках.
    zoom: f32,
    /// Ширина колонки авторов строк в пикселях до масштабирования; ноль - колонки нет.
    blame: f32,
    /// Справа от редактора - предпросмотр Markdown.
    preview: bool,
    /// Доля места редактора под предпросмотром Markdown; её меняют, таская границу.
    share: f32,
}

/// Файл интерфейса и объявленные в нём методы: имя, строка и символ имени.
pub type Parent = (PathBuf, Vec<(String, usize, usize)>);

/// Время правки и размер файла на диске.
type Stamp = (Option<SystemTime>, u64);

/// Часть окна под указателем мыши.
#[derive(Clone, Copy, PartialEq)]
enum Zone {
    /// Предпросмотр Markdown справа от редактора.
    Aside,
    /// Граница между текстом и предпросмотром Markdown, за которую её тянут.
    AsideGrip,
    /// Край окна, за который меняют его размер.
    Edge(ResizeDirection),
    /// Заголовок окна; кнопка окна под указателем, если она есть.
    Title(Option<paint::Button>),
    Panel,
    /// Граница панели файлов, за которую её тянут.
    Grip,
    Tabs,
    Pane,
}

/// Что делать с областью просмотра после команды.
enum Follow {
    /// Не трогать.
    Stay,
    /// Сразу сдвинуть так, чтобы курсор был виден.
    Reveal,
    /// Проехать доездом столько строк вместе с курсором.
    Glide(f64),
}

/// Результат работы фонового потока.
pub enum Event {
    Loaded(Result<Buffer, String>),
    /// Ответ на запрос вставки: текст, `None`, если вставлять нечего, либо текст ошибки.
    Pasted(Result<Option<String>, String>),
    /// Содержимое каталога для дерева файлов либо текст ошибки.
    Listed(PathBuf, Result<Vec<Entry>, String>),
    /// Недавние проекты для стартового экрана: каталог и его подпись.
    Recent(Vec<(PathBuf, String)>),
    /// Ответ диалога выбора папки: каталог, `None`, если диалог закрыт, либо текст ошибки.
    Chosen(Result<Option<PathBuf>, String>),
    /// Вхождения поиска в показанном файле: номер запроса, строка и столбцы начала и конца.
    Found(u64, Vec<(usize, usize, usize)>),
    /// Строки, найденные поиском по проекту: номер запроса и список.
    /// Строки, найденные поиском по проекту: номер запроса, строки и есть ли их больше.
    Grepped(u64, Vec<grep::Line>, bool, Option<String>),
    /// Замечания своих проверок по файлам; `true` - проверена вся область из настроек.
    Checked(checks::Checked),
    /// Строки подсказки о слове готовы: номер ожидания и подсказка.
    Informed(u64, info::Info),
    /// Файлы проекта, пути от его корня: для быстрого открытия.
    Files(Vec<String>),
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
    /// Отчёт о подключениях записан в этот файл, либо текст ошибки.
    Connected(String),
    /// Файлы, изменённые от ревизии просмотра.
    Reviewed(Vec<Hit>),
    /// Строки файла, изменённые от ревизии просмотра.
    Changed(PathBuf, Vec<usize>),
    /// Кто менял строки файла, по записи на строку; у файла вне репозитория список пуст.
    Blamed(PathBuf, Vec<Option<Blame>>),
    /// Картинка из файла декодирована, либо текст ошибки.
    Pictured(PathBuf, Result<Picture, String>),
    /// PDF разобран, либо текст ошибки.
    PdfOpened(PathBuf, Result<crate::pdf::Document, String>),
    /// Страница PDF нарисована: файл, номер, ширина в пикселях.
    PdfPage(PathBuf, usize, usize, Arc<Picture>),
    /// Открывается архив: вкладка показывает его, пока читается содержимое.
    ArchiveOpened(PathBuf, crate::archive::Format),
    /// Содержимое архива прочитано, либо текст, почему предпросмотра нет.
    ArchiveListed(PathBuf, Result<crate::archive::Listing, String>, String),
    /// Текст разобран для предпросмотра справа. Поток разбирает просьбы по порядку, так что
    /// пришедшее - не старее показанного.
    Preview(PathBuf, crate::preview::Preview),
    /// Видео: строка сведений о нём; кадр-превью приходит как `Pictured`.
    Video(PathBuf, String),
    /// Архив распакован: в эту папку или файл, либо текст ошибки.
    Unpacked(PathBuf, Result<PathBuf, String>, String),
    /// Значок приложения для заголовка окна прочитан.
    Favicon(Picture),
    /// Изменения на диске: пути, которых они коснулись, и признак потерянных событий.
    Disk(Vec<PathBuf>, bool),
    /// Файл вкладки сверен с диском: путь, состояние текста на момент сверки и итог.
    Rechecked(PathBuf, u64, disk::Outcome),
    /// Текст файла прочитан с диска по выбору стереть правки вкладки.
    Restored(Result<Buffer, String>, u64, Option<Stamp>),
    /// Отметка диска о файле на момент его чтения или записи; `None` - файла нет.
    Stamped(PathBuf, Option<Stamp>),
    /// Файл, изменившийся на диске, прочитан заново: состояние текста вкладки при сверке
    /// и отметка диска, снятая перед чтением.

    /// Итог создания, переименования или удаления файла либо текст ошибки.
    Filed(Result<Filed, String>),
    /// Прочитан прошлый сеанс проекта: раскрытые каталоги, вкладки и показанная вкладка.
    Resumed(Vec<PathBuf>, Vec<PathBuf>, Option<PathBuf>),
    /// Файл настроек записан с экрана настроек: его новый текст.
    Tuned(Result<String, String>),
    /// Найден интерфейс, названный в файле: файл, имя интерфейса и что в нём объявлено.
    Parented(PathBuf, String, Parent),
    /// Сохранённые чаты Claude для списка в панели файлов.
    Chats(Vec<Hit>),
    /// Событие чата Claude со стенограммой по этому пути.
    Chat(PathBuf, crate::chat::Told),
    /// Команда языкового сервера модуля языка с этим номером готова; `None` - сервера нет.
    Provided(usize, Result<Option<String>, String>),
    /// Ответ языкового сервера с этим номером запуска.
    Served(u64, serde_json::Value),
    /// Языковой сервер с этим номером запуска завершился.
    Stopped(u64),
    /// Ошибка фонового потока, которую надо показать в строке статуса.
    Failed(String),
    /// По каждому записанному файлу: состояние редактора, попавшее на диск, либо текст ошибки.
    Saved(Vec<(PathBuf, Result<u64, String>)>),
}

struct App {
    painter: Painter,
    /// Стоит раньше окна: поток буфера обмена останавливается до закрытия дисплея и при панике.
    clipboard: Option<Clipboard>,
    /// Место, куда запрошена вставка, пока на запрос нет ответа.
    pasting: Option<Place>,
    /// Сообщение о буфере обмена в строке статуса до следующего действия.
    notice: Option<String>,
    /// Строка ввода, открытая на месте строки статуса.
    prompt: Option<Prompt>,
    /// Список в панели файлов: найденное в проекте или файлы для быстрого открытия.
    hits: Vec<Hit>,
    /// Выбранная строка списка и позиция его области просмотра в строках.
    hit: usize,
    hits_scroll: List,
    /// Панель файлов показывает список, а не дерево.
    listing: bool,
    /// Вхождения поиска в показанном файле; их же подсвечивает отрисовка.
    found: Arc<Vec<(usize, usize, usize)>>,
    /// Номера последних запросов поиска в файле и по проекту: ответы на прежние отбрасываются.
    searched: u64,
    grepped: u64,
    /// Окошко поиска по проекту: найденное и выбранное.
    grep: grep::Grep,
    /// Файлы проекта для быстрого открытия, пути от его корня.
    files: Vec<String>,
    /// Каталог, в котором строка ввода создаёт новое, либо путь, который она переименовывает.
    target: PathBuf,
    /// Путь, удаление которого ждёт второго нажатия Delete.
    doomed: Option<PathBuf>,
    /// Файл и место в нём, на которое курсор встанет после открытия.
    landing: Option<(PathBuf, Cursor)>,
    /// Очередь потока подсветки синтаксиса; `None`, когда поток остановился.
    syntax: Option<Sender<Request>>,
    /// Ревизия, от которой окно показывает изменения: просмотр ветки или запроса на слияние.
    base: Option<String>,
    /// Подпись просматриваемой ветки или запроса на слияние и число изменённых в нём файлов.
    label: Option<String>,
    reviewed_files: usize,
    /// Шаг подготовки просмотра, пока она идёт.
    viewing: Option<usize>,
    /// Файлы, изменённые от ревизии просмотра, и каталоги, в которых они лежат.
    reviewed: HashSet<PathBuf>,
    /// Список изменённых файлов просили показать в панели.
    listing_review: bool,
    /// С какого времени идёт фоновая работа и какой кадр её знака нарисован.
    busy_since: Option<Instant>,
    spun: Option<usize>,
    /// Строки открытых файлов, изменённые от ревизии просмотра.
    changes: HashMap<PathBuf, Arc<Vec<usize>>>,
    /// Запущенные языковые серверы по командам запуска и команды языков из настроек.
    services: HashMap<String, servers::Service>,
    commands: [String; Language::MODULES.len()],
    /// История переходов: места, к которым можно вернуться, и места, с которых вернулись.
    back: Vec<(PathBuf, Cursor)>,
    forward: Vec<(PathBuf, Cursor)>,
    /// Идёт переход по истории: он сам в неё не записывается.
    traveling: bool,
    /// Прошлый сеанс проекта прочитан: нынешний можно записывать поверх.
    session_read: bool,
    /// Последнее записанное состояние окна и сеанса (файл и текст) и время проверки.
    written: Vec<(PathBuf, String)>,
    kept_at: Instant,
    /// Проверка состояния отложена: с прошлой прошло слишком мало времени.
    keep_due: bool,
    /// Каталоги, которые дерево раскроет, как только они появятся в нём: из прошлого сеанса.
    unfold: HashSet<PathBuf>,
    /// Вкладка прошлого сеанса, которая станет показанной, когда его вкладки откроются.
    resumed: Option<PathBuf>,
    /// Что известно о тексте открытых файлов из подсветки и сервера.
    parsed: HashMap<PathBuf, view::Parsed>,
    /// Очередь потока разбора для предпросмотра справа.
    blocks_queue: Option<std::sync::mpsc::Sender<(PathBuf, pepe_core::Snapshot)>>,
    /// Что известно об интерфейсе, названном в файле: файл интерфейса и объявленные в нём
    /// методы (имя, строка, символ). `None` - вопрос серверу задан, ответа ещё нет.
    parents: HashMap<(PathBuf, String), Option<Parent>>,
    /// Слово-ссылка: файл, строка и границы слова, у которого сервер нашёл определение.
    link: Option<(PathBuf, (usize, usize, usize))>,
    /// Слово под указателем при зажатом Ctrl, о котором уже спросили: строка и начало.
    hovering: Option<(usize, usize)>,
    /// Вопрос об определении, заданный, пока сервер языка готовился: метод и файл.
    wish: Option<(&'static str, PathBuf)>,
    /// Сколько процентов проекта проиндексировал языковой сервер, если он это сообщает.
    indexed: Option<u64>,
    /// Готовые команды языковых серверов по номерам модулей языков (пустая - сервера у языка
    /// нет) и модули, серверы которых сейчас готовятся.
    provided: HashMap<usize, String>,
    providing: HashSet<usize>,
    /// Настройки, которые сейчас действуют.
    settings: settings::Settings,
    /// Всплывающий список в редакторе: меню по правой кнопке или выбор из нескольких мест.
    menu: Option<menu::Menu>,
    /// Предпросмотр Markdown включён: Ctrl+Shift+V.
    markdown: bool,
    /// Тянут границу предпросмотра Markdown.
    sizing: bool,
    /// Слежка за каталогами проекта и вкладок.
    watcher: Option<crate::watch::Watcher>,
    /// Что случилось на диске с файлами вкладок, о чём ещё не спросили.
    disk: HashMap<PathBuf, disk::Disk>,
    /// Выбранная кнопка вопроса о файле.
    answer_at: usize,
    /// Запись касается только этого файла: выбрано записать свой текст поверх диска.
    save_only: Option<PathBuf>,
    /// Протяжка выделения в поле ввода окошка и прошлое нажатие в нём: второе подряд в то же
    /// место выделяет слово.
    input_drag: bool,
    input_clicked: Option<(Instant, usize)>,
    /// Время прошлого нажатия в заголовке окна: второе подряд разворачивает окно.
    title_clicked: Option<Instant>,
    /// Нажимаемое место под указателем, подсвеченное, и нужна ли над ним рука-указатель.
    hot: paint::Hover,
    pointing: bool,
    /// Ошибки и предупреждения по файлам для показа: от языковых серверов (`served`) и своих
    /// проверок (`checked`) вместе.
    problems: HashMap<PathBuf, Vec<problems::Problem>>,
    served: HashMap<PathBuf, Vec<problems::Problem>>,
    checked: HashMap<PathBuf, Vec<problems::Problem>>,
    /// Очередь рабочего потока своих проверок, номер последнего задания и номер задания,
    /// чей итог показан для файла: старый итог не затирает свежий.
    check_queue: Option<std::sync::mpsc::Sender<checks::Job>>,
    /// Подчёркивания ошибок по файлам и файлы с ошибками: считаются, когда ошибки меняются,
    /// а не на каждом кадре.
    underlined: HashMap<PathBuf, problems::Underlines>,
    /// Последние фразы дополнения: файл, ревизия, строка и набранное - и найденное.
    phrased: Option<complete::Phrased>,
    broken: Arc<Vec<PathBuf>>,
    check_generation: u64,
    check_seen: HashMap<PathBuf, u64>,
    /// Номер ожидания проверки показанного файла после правки.
    /// Срок проверки показанного файла после затихшего набора.
    check_at: Option<(Instant, PathBuf)>,
    /// Текст ошибки под указателем и точка, у которой он всплывает.
    tip: Option<((f64, f64), String, bool)>,
    /// Слово, на котором стоит указатель, номер ожидания и показанная подсказка о слове.
    lingering: Option<info::Word>,
    linger_id: u64,
    /// Срок, когда спросить о слове под указателем.
    linger_at: Option<Instant>,
    info: Option<info::Info>,
    /// Подсказки, уже полученные от сервера: файл, номер текста и слово.
    infos: HashMap<(PathBuf, u64, info::Word), Vec<info::InfoLine>>,
    /// Точка редактора, у которой встанет список мест, спрошенный щелчком по знаку в колонке
    /// номеров строк.
    menu_at: Option<(f64, f64)>,
    /// Выбранные раздел и строка экрана настроек, пока он показан.
    setup: Option<(usize, usize)>,
    /// Строки последнего отчёта о подключениях.
    report: Vec<String>,
    /// Работающие чаты Claude по путям стенограмм: процесс и число ходов, которых он не закончил.
    chats: HashMap<PathBuf, (crate::chat::Chat, usize)>,
    /// Запросы разрешений от чатов: стенограмма, номер запроса, вопрос, входные данные вызова.
    permits: VecDeque<(PathBuf, String, String, serde_json::Value)>,
    /// Команда запуска Claude Code из настроек.
    claude: String,
    /// Узел GitLab из настроек: только ему показывается токен.
    gitlab: String,
    /// Ветки origin для строки выбора ветки.
    branch_names: Vec<String>,
    /// Текущая ветка проекта (пустая - её нет) и его локальные ветки.
    head: String,
    local_names: Vec<String>,
    /// Что стоит за строками списка переключения ветки: имя и из origin ли она; у заголовка
    /// группы ничего.

    /// Вставку из буфера обмена просила строка ввода.
    pasting_prompt: bool,
    /// Кто менял строки открытых файлов, по сведениям git.
    blames: HashMap<PathBuf, Arc<Vec<Option<Blame>>>>,
    /// Показывать ли подпись строки под курсором: из настроек.
    blaming: bool,
    /// Отметки диска об открытых файлах: какими редактор их прочёл или записал.
    stamps: HashMap<PathBuf, Stamp>,
    /// Вкладки с видом вместо текста: картинка, PDF, архив.
    views: view::Views,
    /// Картинку тянут мышью: прошлое место указателя.
    panning: Option<(f64, f64)>,
    shown_frame: Option<usize>,
    /// Включённые модули языков, по номерам из `Language::MODULES`.
    languages: [bool; Language::MODULES.len()],
    /// Подписи фоновой работы, которая идёт сейчас: первая показана в строке статуса.
    busy: Vec<Work>,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    /// Открытые файлы в порядке вкладок и номер показанного.
    tabs: Vec<Editor>,
    active: usize,
    /// Дерево файлов проекта; с пустым корнем проект не открыт и показан стартовый экран.
    tree: Tree,
    /// Недавние проекты на стартовом экране: каталог и его подпись.
    recent: Vec<(PathBuf, String)>,
    /// Выбранная строка стартового экрана: ноль - "Открыть папку", дальше недавние проекты.
    picked: usize,
    chooser: Chooser,
    /// Показан диалог выбора папки: второй не открывается.
    choosing: bool,
    split: Split,
    /// Ширина, с которой спрятанная панель покажется снова.
    kept: f32,
    /// Границу панели тянут мышью.
    resizing: bool,
    /// Клавиши принимает панель файлов, а не редактор.
    browsing: bool,
    /// Верхний видимый ряд вкладок.
    tab_top: usize,
    /// Путь пальцев над вкладками, ещё не набравший на ряд.
    tabs_drag: f64,
    scroller: Scroller,
    /// Место, на которое встанет предпросмотр поиска, когда покажется его файл: файл, начало
    /// и конец найденного.
    peek_at: Option<(PathBuf, Cursor, Cursor)>,
    /// Доезд горизонтальной прокрутки колесом, в символах.
    sideways: Scroller,
    /// Доезд и инерция прокрутки дерева файлов.
    tree_glide: Scroller,
    /// Верх области просмотра в прошлом кадре: по его смене замечается прокрутка.
    shown: f64,
    /// Время последней прокрутки или ухода указателя с полосы прокрутки; `None`, когда она погасла.
    scrolled: Option<Instant>,
    /// Указатель стоит на полосе прокрутки.
    hovered: bool,
    /// Ползунок взят мышью на столько пикселей ниже своего верха.
    grabbed: Option<f64>,
    /// Указатель мыши в пикселях от левого верхнего угла окна.
    mouse: PhysicalPosition<f64>,
    /// Он же от левого верхнего угла редактора.
    pointer: PhysicalPosition<f64>,
    zone: Zone,
    /// Вид указателя, выставленный окну.
    icon: CursorIcon,
    /// Левая кнопка мыши зажата после нажатия в тексте.
    dragging: bool,
    /// Время прошлого шага автопрокрутки при протяжке; `None`, пока она не идёт.
    dragged: Option<Instant>,
    modifiers: ModifiersState,
    focused: bool,
    /// Время последнего действия с курсором: от него отсчитывается мигание.
    blinked: Instant,
    /// Виден ли курсор по расчёту последнего кадра.
    caret: bool,
    /// Время и место прошлого нажатия кнопки мыши: по ним распознаётся двойной клик.
    clicked: Option<(Instant, Cursor)>,
    /// Сколько нажатий подряд пришлось в одно место.
    clicks: usize,
    guard: Guard,
    /// Поток, пишущий файл.
    saver: Option<JoinHandle<()>>,
    proxy: EventLoopProxy<Event>,
    error: Option<Box<dyn Error>>,
}

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Outcome {
        let attributes = Window::default_attributes()
            .with_title(self.title())
            // Идентификатор окна совпадает с именем ярлыка `pepe.desktop`.
            .with_name("pepe", "pepe")
            // Рамку и заголовок окна рисует редактор сам.
            .with_decorations(false);
        // Окно встаёт таким, каким его закрыли: развёрнутым либо прежнего размера.
        let kept =
            crate::log::state().and_then(|state| fs::read_to_string(state.join("window")).ok());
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
        match crate::watch::Watcher::start(self.proxy.clone()) {
            Ok(mut watcher) => {
                watcher.watch(self.tree.root());
                self.watcher = Some(watcher);
            }
            Err(error) => log!("слежка за диском не запущена: {error}"),
        }
        // Значок заголовка - установленный значок приложения из темы значков пользователя.
        let (proxy, size) = (
            self.proxy.clone(),
            if window.scale_factor() > 1.5 { 128 } else { 64 },
        );
        thread::spawn(move || {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            let path = format!(".local/share/icons/hicolor/{size}x{size}/apps/pepe.png");
            // Без установленного значка заголовок остаётся без него.
            if let Ok(picture) = crate::picture::open(&home.join(path)) {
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
        self.clipboard =
            Some(unsafe { Clipboard::new(display.display.as_ptr(), self.proxy.clone()) });

        Ok(())
    }

    fn draw(&mut self) -> Outcome {
        let now = Instant::now();
        self.caret = !self.browsing && caret(self.focused, now - self.blinked);
        self.spun = self.spin().map(|(frame, _)| frame);
        let (status, welcome, note) = (self.status(), self.is_welcome(), self.note());
        let aside = self.aside();
        let changed = self.changed();
        let setup = self
            .setup
            .map(|(section, row)| (section, row, self.setup_rows(section)));
        let steps = self.viewing.map(|step| (step, self.steps(step)));
        let head = self.head();
        // Колонка авторов есть, пока она включена и показан текст файла из репозитория.
        let authors = self
            .authors()
            .filter(|_| self.blaming && self.setup.is_none());
        let blamed = authors.is_some();
        self.split.blame = if blamed { BLAME } else { 0.0 };
        // Предпросмотр Markdown стоит справа, пока он включён и показан файл Markdown.
        let markdown = (self.tabs.get(self.active)).is_some_and(|editor| {
            let path = editor.buffer().path();
            Language::of(path) == Some(Language::Markdown) || paint::is_table(path)
        });
        self.split.preview = self.markdown && markdown && self.setup.is_none() && !self.grepping();
        self.slide_tabs(0, false);
        // Число рядов вкладок и размер окна сдвигают редактор под неподвижным указателем.
        self.point();
        self.aim();
        let gliding = self.glide_lists(now) | self.pdf_step(now) | self.archive_step(now);
        let pdf_frame = self.pdf_frame();
        // Кадр анимации картинки показанной вкладки.
        let animated = (self.tabs.get(self.active)).and_then(|editor| {
            let path = editor.buffer().path();
            Some((path.to_owned(), self.frame_now(path)?.0))
        });
        if self.sideways.is_gliding() {
            let columns = self.sideways.step(now);
            // Доезд упёрся в край строк.
            if columns != 0.0 && !self.slide(columns) {
                self.sideways.stop();
            }
        }
        let heading = self.title();
        // Место подсказки о слове: под его началом.
        // Подсказка о слове и ошибка под указателем встают под начало слова.
        let word = (self.info.as_ref())
            .map(|info| info.word)
            .or(self.lingering);
        let info_at = word.and_then(|(line, column, _)| self.spot(Cursor { line, column }));
        let question = self.question();
        let grepping = self.grepping();
        let modal = self.listing_modal();
        let from = (self.grep.peek.as_ref())
            .filter(|_| grepping)
            .and_then(|peek| peek.from.as_ref())
            .and_then(|path| self.tab_of(path));
        // Окошко поиска по файлу: набранное и счётчик найденного ("0" - ничего).
        let finding = (self.prompt.as_ref())
            .filter(|prompt| prompt.ask == Ask::Find)
            .map(|prompt| {
                let counter = match (self.counter(), prompt.text.is_empty()) {
                    (counter, _) if !counter.is_empty() => counter.trim().to_owned(),
                    (_, true) => String::new(),
                    (_, false) => "0".to_owned(),
                };

                (
                    (prompt.text.clone(), prompt.caret, prompt.selection()),
                    counter,
                )
            });
        let Some(surface) = &mut self.surface else {
            return Ok(());
        };
        let maximized = surface.window().is_maximized();
        let size = surface.window().inner_size();
        let scale = scale(surface.window(), self.split);
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        if self.scroller.is_gliding() {
            let lines = self.scroller.step(now);
            // Доезд упёрся в край файла.
            if let Some(editor) = self.tabs.get_mut(self.active)
                && lines != 0.0
                && !editor.apply(Command::Scroll(lines))
            {
                self.scroller.stop();
            }
        }
        let mut bar = 0;
        if let Some(editor) = self.tabs.get(self.active) {
            if std::mem::replace(&mut self.shown, editor.top()) != editor.top() {
                self.scrolled = Some(now);
            }
            let held = self.hovered || self.grabbed.is_some();
            bar = bar_alpha(held, self.scrolled.map(|at| now - at));
            if bar == 0 {
                self.scrolled = None;
            }
        }
        surface.resize(width, height)?;
        // Запрос кадра уходит композитору вместе с показом; после `buffer_mut` окно недоступно.
        surface.window().pre_present_notify();
        let mut frame = surface.buffer_mut()?;
        let stride = size.width as usize;
        let Split {
            panel,
            tab_rows,
            blame,
            preview,
            share,
            ..
        } = self.split;
        let preview = if preview { share } else { 0.0 };
        let layout = paint::layout(
            stride,
            size.height as usize,
            scale,
            panel,
            tab_rows,
            blame,
            preview,
        );
        // Экран настроек стоит на месте редактора.
        let editor = self.tabs.get(self.active).filter(|_| self.setup.is_none());
        // Под окошком поиска по проекту - вкладка, показанная до него: показанная сейчас
        // вкладка - файл предпросмотра в окошке.
        let behind = match from {
            Some(index) => self.tabs.get(index),
            None => editor.filter(|_| !grepping),
        };
        let apart = grepping && from.is_some_and(|index| index != self.active);
        self.painter.annotate(note);
        self.painter.changed(changed);
        let parsed = editor.and_then(|editor| self.parsed.get(editor.buffer().path()));
        self.painter
            .foldable(parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.foldable)));
        self.painter
            .contracts(parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.contracts)));
        self.painter
            .ups(parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.up_lines)));
        let link = self
            .link
            .as_ref()
            .filter(|(file, _)| editor.is_some_and(|editor| editor.buffer().path() == file));
        self.painter.link(link.map(|(_, word)| *word));
        let underlines = editor.and_then(|editor| self.underlined.get(editor.buffer().path()));
        self.painter
            .problems(underlines.cloned().unwrap_or_default());
        self.painter.broken(Arc::clone(&self.broken));
        let mut pane = Canvas::new(&mut frame, stride, layout.pane);
        // Вкладка под окошком рисуется своими цветами, без знаков и ошибок показанной.
        let shown_tint = self.painter.tinted();
        if apart {
            let parsed = behind.and_then(|editor| self.parsed.get(editor.buffer().path()));
            self.painter
                .tint(parsed.and_then(|parsed| parsed.colors.clone()));
            self.painter.foldable(Arc::default());
            self.painter.contracts(Arc::default());
            self.painter.ups(Arc::default());
            self.painter.problems(Arc::default());
            self.painter.link(None);
        }
        let shown_picture =
            behind.and_then(|editor| view::picture_of(&self.views, editor.buffer().path()));
        let zoom = shown_picture.and_then(|view| view.zoom);
        let video = shown_picture.is_some_and(|view| view.video.is_some());
        self.painter.zoom(zoom);
        let animation = animated
            .filter(|(path, _)| behind.is_some_and(|editor| editor.buffer().path() == path))
            .map(|(_, index)| index);
        self.shown_frame = animation;
        self.painter.frame(animation.unwrap_or(0));
        self.painter.video(video);
        self.painter.pane(
            &mut pane,
            scale,
            behind,
            self.caret && !grepping,
            (&status, &aside),
        );
        // PDF - страницы на месте текста.
        let pdf = behind.and_then(|editor| view::pdf_of(&self.views, editor.buffer().path()));
        if let (Some(view), Some(frame)) = (pdf, pdf_frame) {
            let placed = crate::pdf::layout(&view.document.pages, frame.width, frame.gap);
            let top = view.scroll.top() * frame.line as f64;
            let place = (frame.left, frame.width);
            (self.painter).pdf(&mut pane, scale, &placed, &view.drawn, place, top);
            let thumbs = crate::pdf::layout(&view.document.pages, frame.thumb, frame.thumb_gap());
            let strip = (frame.strip, frame.thumb, frame.pad);
            let top = view.strip.top() * frame.line as f64;
            (self.painter).pdf_strip(
                &mut pane,
                scale,
                &thumbs,
                &view.thumbs,
                strip,
                top,
                view.current,
            );
        }
        // Архив - карточка с кнопкой распаковки и список файлов.
        let archive = behind.and_then(|editor| {
            let path = editor.buffer().path();
            Some((path, view::archive_of(&self.views, path)?))
        });
        if let Some((path, view)) = archive {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default();
            let title = format!("Архив {} · {name}", view.format.name());
            let texts = (title.as_str(), view.summary(), view.button());
            let texts = (texts.0, texts.1.as_str(), texts.2.as_str());
            let top = view.scroll.top();
            (self.painter).archive(&mut pane, scale, texts, view.entries(), top, archives::size);
        }
        if apart {
            self.painter.tint(shown_tint);
            let parsed = editor.and_then(|editor| self.parsed.get(editor.buffer().path()));
            self.painter
                .foldable(parsed.map_or_else(Arc::default, |parsed| Arc::clone(&parsed.foldable)));
            let underlines = editor.and_then(|editor| self.underlined.get(editor.buffer().path()));
            self.painter
                .problems(underlines.cloned().unwrap_or_default());
        }
        if let Some(editor) = behind
            && bar != 0
            && !grepping
        {
            self.painter.bar(&mut pane, scale, editor, bar);
        }

        if let Some(editor) = editor.filter(|editor| editor.buffer().is_supported() && !grepping) {
            self.painter.marks(&mut pane, scale, editor);
        }
        if let Some((section, row, rows)) = &setup {
            self.painter
                .form(&mut pane, scale, &setup::SECTIONS, *section, rows, *row);
        } else if welcome {
            self.painter
                .welcome(&mut pane, scale, &self.recent, self.picked);
        }
        // Поиск по файлу - окошком в правом верхнем углу редактора.
        if let Some((text, counter)) = &finding {
            let input = paint::Input {
                text: &text.0,
                caret: text.1,
                selection: text.2,
            };
            self.painter.findbar(&mut pane, scale, input, counter);
        }
        if let Some(menu) = &self.menu {
            // Длинный список виден окном с `top`.
            let rows = menu.shown();
            let files = menu.files();
            let place = (menu.at, menu.scroll.top());
            (self.painter).popup(
                &mut pane,
                scale,
                place,
                &rows,
                menu.picked,
                files,
                &menu.marks,
            );
            // Набранное для быстрого поиска - строкой над списком.
            if !menu.filter.is_empty() {
                let line = paint::line_height(scale) as f64;
                let found = format!("поиск: {}▏  ({})", menu.filter, menu.rows.len());
                let above = (menu.at.0, (menu.at.1 - line - 2.0).max(0.0));
                self.painter.popup(
                    &mut pane,
                    scale,
                    (above, 0.0),
                    &[(found.as_str(), "")],
                    usize::MAX,
                    false,
                    &[],
                );
            }
        }
        let shown = editor.map(|editor| editor.buffer().path());
        let info = (self.info.as_ref())
            .filter(|info| Some(info.file.as_path()) == shown && self.menu.is_none());
        if let (Some(info), Some(at)) = (info, info_at) {
            let rows: Vec<_> = (info.lines.iter())
                .map(|line| paint::InfoRow {
                    text: &line.text,
                    colors: &line.colors,
                    code: line.code,
                })
                .collect();
            let error = (self.tip.as_ref()).map(|(_, text, error)| (text.as_str(), *error));
            self.painter.info(&mut pane, scale, at, &rows, error);
        } else if let Some((at, text, error)) = self
            .tip
            .as_ref()
            .filter(|_| self.menu.is_none() && editor.is_some())
        {
            // Ошибка сразу в том же окошке и на том же месте, где к ней добавится подсказка.
            let at = info_at.unwrap_or(*at);
            self.painter
                .info(&mut pane, scale, at, &[], Some((text.as_str(), *error)));
        }
        // Поиск файла и символа - окошком посреди редактора, без предпросмотра.
        self.painter.compact(modal);
        if modal {
            let typed = self
                .prompt
                .as_ref()
                .map_or("", |prompt| prompt.text.as_str());
            let root_name = (self.tree.root().file_name())
                .map_or(String::new(), |name| name.to_string_lossy().into_owned());
            let rows: Vec<_> = (self.hits.iter())
                .map(|hit| {
                    // Строка - имя и где лежит: у файла путь из подписи, у символа - то, что
                    // сервер сказал о нём, и путь.
                    let (text, place) = match hit.label.split_once("   ") {
                        Some((symbol, path)) => (symbol, path.to_owned()),
                        None => {
                            let (dir, name) = hit
                                .label
                                .rsplit_once('/')
                                .unwrap_or(("", hit.label.as_str()));
                            // Файл в корне - имя папки проекта, а не пустое место.
                            let dir = match dir.is_empty() {
                                true => root_name.clone(),
                                false => dir.to_owned(),
                            };

                            (name, dir)
                        }
                    };
                    let name = (hit.path())
                        .and_then(Path::file_name)
                        .and_then(|name| name.to_str())
                        .unwrap_or("");

                    paint::FoundRow {
                        text,
                        colors: &[],
                        found: (0, 0),
                        pieces: (crate::fuzzy::find(typed, text))
                            .map_or(Vec::new(), |found| found.marks),
                        name,
                        place,
                    }
                })
                .collect();
            let title = match self.prompt.as_ref().map(|prompt| prompt.ask) {
                Some(Ask::Symbol) => "Класс, метод, константа",
                _ => "Файл",
            };
            let status = match self.hits.len() {
                0 => String::new(),
                count => format!("найдено: {count}"),
            };
            let input = self.prompt.as_ref().map_or(EMPTY, Prompt::input);
            let (top, picked) = (self.hits_scroll.top(), self.hit);
            self.painter.finder(
                &mut pane,
                scale,
                (title, &status),
                input,
                &rows,
                (top, picked),
            );
        }
        if grepping {
            let rows: Vec<_> = (self.grep.lines.iter())
                .map(|line| {
                    let name = line.name.rsplit('/').next().unwrap_or(&line.name);

                    paint::FoundRow {
                        text: &line.text,
                        colors: &line.colors,
                        found: line.found,
                        pieces: Vec::new(),
                        name,
                        place: format!("{name}:{}", line.line + 1),
                    }
                })
                .collect();
            let status = match (self.grep.busy, self.grep.lines.len(), self.grep.more) {
                (true, ..) => "ищу…".to_owned(),
                (_, 0, _)
                    if self
                        .prompt
                        .as_ref()
                        .is_some_and(|prompt| prompt.text.is_empty()) =>
                {
                    String::new()
                }
                (_, 0, _) => match &self.grep.guess {
                    Some(guess) => format!("ничего не найдено. Искать «{guess}»? Enter"),
                    None => "ничего не найдено".to_owned(),
                },
                (_, count, true) => format!("больше {count}, показаны первые"),
                (_, count, false) => format!("найдено строк: {count}"),
            };
            let input = self.prompt.as_ref().map_or(EMPTY, Prompt::input);
            let (top, picked) = (self.grep.scroll.top(), self.grep.picked);
            self.painter.finder(
                &mut pane,
                scale,
                ("Найти в проекте", &status),
                input,
                &rows,
                (top, picked),
            );
            // Предпросмотр - редактор показанной вкладки, если это файл выбранной строки.
            let picked = self
                .grep
                .lines
                .get(self.grep.picked)
                .map(|line| line.path.as_path());
            if let Some(editor) = editor.filter(|editor| Some(editor.buffer().path()) == picked) {
                let caret = self.caret && self.grep.peek.as_ref().is_some_and(|peek| peek.focused);
                self.painter.peek(&mut pane, scale, editor, caret);
            }
        }
        if let Some(question) = &question {
            let focused = self.answer_at.min(question.buttons.len() - 1);
            let parts = (question.title, question.text, question.buttons);
            self.painter.question(&mut pane, scale, parts, focused);
        }
        if let Some((step, rows)) = &steps {
            let rows: Vec<_> = rows
                .iter()
                .map(|(text, hint)| (text.as_str(), hint.as_str()))
                .collect();
            let at = (
                layout.pane.width as f64 * 0.25,
                layout.pane.height as f64 * 0.3,
            );
            self.painter
                .popup(&mut pane, scale, (at, 0.0), &rows, *step, false, &[]);
        }
        if let Some(editor) = editor.filter(|_| layout.preview.width > 0) {
            let mut aside = Canvas::new(&mut frame, stride, layout.preview);
            let ready = self.parsed.get(editor.buffer().path());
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
        let hovered = match self.zone {
            Zone::Title(button) => button,
            _ => None,
        };
        self.painter
            .title(&mut title, scale, &heading, hovered, maximized);
        let mut tabs = Canvas::new(&mut frame, stride, layout.tabs);
        self.painter.tabs(
            &mut tabs,
            scale,
            &self.tabs,
            self.active,
            self.tab_top,
            self.tree.root(),
        );
        if let (Some(editor), Some(blames), true) = (editor, &authors, layout.blame.width > 0) {
            let mut column = Canvas::new(&mut frame, stride, layout.blame);
            self.painter.authors(&mut column, scale, blames, editor);
        }
        // Дерево и список занимают панель между шапкой просмотра и кнопкой настроек.
        let line = paint::line_height(scale);
        let (above, below) = (head.len() * line, line);
        let inner = paint::Area {
            top: layout.panel.top + above,
            height: layout.panel.height.saturating_sub(above + below),
            ..layout.panel
        };
        let mut panel = Canvas::new(&mut frame, stride, inner);
        let shown = editor.map(|editor| editor.buffer().path());
        if self.listing {
            let rows = self
                .hits
                .iter()
                .map(|hit| (hit.label.as_str(), hit.path().unwrap_or(Path::new(""))));
            self.painter
                .list(&mut panel, scale, rows, self.hit, self.hits_scroll.top());
        } else {
            self.painter.tree(
                &mut panel,
                scale,
                &self.tree,
                shown,
                self.browsing,
                &self.reviewed,
            );
        }
        let mut panel = Canvas::new(&mut frame, stride, layout.panel);
        self.painter.header(&mut panel, scale, &head);
        self.painter.footer(&mut panel, scale);
        frame.present()?;
        // Следующий кадр нужен доезду и гаснущей полосе прокрутки.
        let moving = self.scroller.is_gliding() || self.sideways.is_gliding() || gliding;
        if moving || (1..255).contains(&bar) {
            surface.window().request_redraw();
        }

        Ok(())
    }

    /// Срабатывают наступившие сроки (проверка после набора, подсказка о слове); возвращает
    /// ближайший оставшийся: к нему цикл событий проснётся.
    fn timers(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self.linger_at.is_some_and(|at| at <= now) {
            self.linger_at = None;
            self.lingered();
        }
        if self.check_at.as_ref().is_some_and(|(at, _)| *at <= now)
            && let Some((_, path)) = self.check_at.take()
        {
            self.check_due(path);
        }
        let check = self.check_at.as_ref().map(|(at, _)| *at);

        self.linger_at.into_iter().chain(check).min()
    }

    /// Кадр анимации картинки `path` сейчас и сколько ему ещё стоять; `None` - не анимация.
    fn frame_now(&self, path: &std::path::Path) -> Option<(usize, std::time::Duration)> {
        let view = self.picture_view(path)?;

        view.picture.frame_at(view.since.elapsed())
    }

    /// Указатель над самой вкладкой: в области редактора, и её не закрывают окошки поиска,
    /// всплывающий список, вопрос о файле или настройки.
    pub(super) fn pane_free(&self) -> bool {
        self.zone == Zone::Pane
            && !self.grepping()
            && !self.listing_modal()
            && self.menu.is_none()
            && self.question().is_none()
            && self.setup.is_none()
    }

    /// Область редактора и масштаб при нынешнем размере окна; `None` - окна ещё нет.
    pub(super) fn pane_frame(&self) -> Option<(paint::Area, f32)> {
        let window = self.surface.as_ref()?.window();

        Some((pane(window, self.split), scale(window, self.split)))
    }

    /// Событие колеса или тачпада в строках при нынешнем масштабе.
    fn wheel(&self, delta: MouseScrollDelta, phase: TouchPhase) -> Wheel {
        let line = (self.surface.as_ref()).map_or(20.0, |surface| {
            paint::line_height(scale(surface.window(), self.split)) as f64
        });

        scroll::wheel(delta, phase, line)
    }

    /// Шаг доезда списков и дерева в кадре; `true` - что-то ещё едет.
    fn glide_lists(&mut self, now: Instant) -> bool {
        let page = self.finder_page();
        let tree_page = self.tree_page();
        let hits_page = match self.listing_modal() {
            true => page,
            false => tree_page.floor().max(1.0) as usize,
        };
        let mut gliding = self.hits_scroll.step(self.hits.len(), hits_page, now);
        gliding |= self.grep.scroll.step(self.grep.lines.len(), page, now);
        if let Some(menu) = &mut self.menu {
            gliding |= menu.scroll.step(menu.rows.len(), menu::FEW, now);
        }
        let tree = &mut self.tree;

        gliding
            | self
                .tree_glide
                .glide(now, |lines| tree.scroll(lines, tree_page))
    }

    /// Применяет команду и ведёт область просмотра за курсором. Начатое движение прерывается,
    /// предупреждение в строке статуса гаснет.
    fn act(&mut self, command: Command, follow: Follow) {
        // В предпросмотре поиска по проекту курсор следует за областью предпросмотра.
        let view = self.peek_view();
        let asking = self.question().is_some();
        let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get_mut(self.active)) else {
            return;
        };
        let edits = matches!(
            command,
            Command::Type(_)
                | Command::Insert(_)
                | Command::NewLine
                | Command::Delete(_)
                | Command::Duplicate
                | Command::Undo
                | Command::Redo
        );
        // Под вопросом о файле текст не правится, пока не выбран ответ: ответ - о нынешнем тексте.
        if edits && asking {
            return;
        }
        // PDF показывается страницами: его текст, даже если он читается, не правится.
        let path = editor.buffer().path();
        let shown = crate::pdf::is_pdf(path) || crate::archive::format(path).is_some();
        if edits && (Self::is_script(path) || shown) {
            return;
        }
        let noticed = self.guard.acted() | self.notice.take().is_some();
        // Команда меняет текст под неподвижным указателем: протяжка, продолженная после неё,
        // выделила бы не то, что пользователь тянул.
        self.dragging = false;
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
                view.map_or(rows(surface.window(), self.split), |view| view.0) as f64,
                glide,
            )
        };
        let scrolled = match follow {
            Follow::Stay => false,
            Follow::Reveal => {
                let shift = shift(0.0);

                editor.apply(Command::Scroll(shift))
            }
            Follow::Glide(lines) => {
                let shift = shift(lines);
                self.scroller.push(shift, Instant::now());

                shift != 0.0
            }
        };
        // По горизонтали область просмотра встаёт к курсору сразу.
        let slid = !matches!(follow, Follow::Stay) && {
            let window = surface.window();
            let scale = scale(window, self.split);
            let width = view.map_or(pane(window, self.split).width, |view| view.1);
            let columns = self.painter.text_columns(width, scale, editor);
            let column = paint::cursor_column(editor);
            let shift = reveal(column, column + 1.0, editor.left(), columns);

            editor.apply(Command::Shift(shift))
        };
        if changed || scrolled || slid || noticed {
            surface.window().request_redraw();
        }
        if edited {
            self.highlight(self.active);
        }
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

    /// Строки шапки панели файлов. В окне просмотра - что просматривается и сколько файлов
    /// изменено; над списком на месте дерева - как вернуть дерево. Иначе шапки нет.
    fn head(&self) -> Vec<String> {
        let Some(label) = self.label.as_ref().filter(|_| self.base.is_some()) else {
            // Над списком на месте дерева - что это за список и как вернуть дерево.
            return match self.listing {
                true => vec![
                    format!("Список: {}", self.hits.len()),
                    "‹ к дереву проекта · Esc".into(),
                ],
                // Над деревом - имя проекта: щелчок по нему открывает список проектов.
                false => match self.tree.root().file_name() {
                    Some(name) => {
                        let project = format!("{} ▾", name.to_string_lossy());
                        // Вторая строка - текущая ветка: щелчок по ней открывает переключение.
                        let branch =
                            (!self.head.is_empty()).then(|| format!("ветка: {} ▾", self.head));

                        std::iter::once(project).chain(branch).collect()
                    }
                    None => Vec::new(),
                },
            };
        };
        let view = if self.listing {
            "только изменённые"
        } else {
            "весь проект"
        };

        vec![
            label.clone(),
            format!("изменено файлов: {} · {view}", self.reviewed_files),
        ]
    }

    /// Строки окна с шагами подготовки просмотра: пройденные, идущий `step` и предстоящие.
    fn steps(&self, step: usize) -> Vec<(String, String)> {
        let spent = self.busy_since.map_or(0, |since| since.elapsed().as_secs());
        let sign = SPINNER[self.spin().map_or(0, |(frame, _)| frame) % SPINNER.len()];
        let rows = vcs::STEPS
            .iter()
            .enumerate()
            .map(|(index, text)| match index.cmp(&step) {
                std::cmp::Ordering::Less => (format!("+ {text}"), String::new()),
                std::cmp::Ordering::Equal => (format!("{sign} {text}…"), format!("{spent} с")),
                std::cmp::Ordering::Greater => (format!("  {text}"), String::new()),
            });

        rows.collect()
    }

    /// Кадр вращающегося знака фоновой работы и время следующего кадра.
    fn spin(&self) -> Option<(usize, Instant)> {
        let since = self.busy_since.filter(|_| !self.busy.is_empty())?;
        let frame = (since.elapsed().as_millis() / SPIN.as_millis()) as u32;

        Some((frame as usize, since + SPIN * (frame + 1)))
    }

    /// Правая часть строки статуса: сколько выделено символов и строк.
    fn aside(&self) -> String {
        let Some(editor) = self.tabs.get(self.active).filter(|_| self.prompt.is_none()) else {
            return String::new();
        };
        let Some((start, end)) = editor.selection() else {
            return String::new();
        };
        let lines = end.line - start.line + 1;
        let lines = if lines > 1 {
            format!(", строк: {lines}")
        } else {
            String::new()
        };

        format!("выделено: {}{lines}", editor.selected_len())
    }

    fn status(&self) -> String {
        let failure =
            (self.guard.failure.as_ref()).map_or(String::new(), |failure| format!(" · {failure}"));
        // Подпись идущей фоновой работы видна при любом содержимом строки.
        // Знак вращается, а после первых секунд рядом идёт счёт времени: видно, что работа жива.
        let spent = self.busy_since.map_or(0, |since| since.elapsed().as_secs());
        let spent = if spent >= 2 {
            format!(" {spent} с")
        } else {
            String::new()
        };
        let sign = SPINNER[self.spin().map_or(0, |(frame, _)| frame) % SPINNER.len()];
        // Индексация показывает ещё и полосу сделанного, когда сервер сообщает долю.
        let done = self
            .indexed
            .filter(|_| {
                matches!(
                    self.busy.first(),
                    Some(&Work::Indexing | &Work::Referencing)
                )
            })
            .map(|done| {
                let filled = (done as usize).min(100) / 10;

                format!(" {}{} {done}%", "█".repeat(filled), "░".repeat(10 - filled))
            });
        let done = done.unwrap_or_default();
        let work = (self.busy.first()).map_or(String::new(), |work| {
            format!(" · {sign} {}…{done}{spent}", work.label())
        });
        let work = match self.permits.front() {
            Some((_, _, about, _)) => {
                format!(
                    " · Ctrl+Enter - да, Ctrl+Delete - нет: Claude просит разрешения на {about}{work}"
                )
            }
            None => work,
        };
        let tail = format!("{failure}{work}");
        // У поиска по проекту строка ввода - в его окошке.
        if let Some(prompt) = self
            .prompt
            .as_ref()
            .filter(|prompt| !matches!(prompt.ask, Ask::Grep | Ask::Find | Ask::File | Ask::Symbol))
        {
            let label = prompt.ask.label();
            let counter = match prompt.ask {
                Ask::Find => self.counter(),
                _ => String::new(),
            };

            // Курсор строки ввода - черта между знаками.
            let (before, after): (String, String) = (
                prompt.text.chars().take(prompt.caret).collect(),
                prompt.text.chars().skip(prompt.caret).collect(),
            );

            return format!(" {label}: {before}▏{after}{counter}{work}");
        }
        let editor = match (
            self.guard.notice().or(self.notice.as_deref()),
            self.tabs.get(self.active),
        ) {
            (Some(notice), _) => return format!(" {notice}{work}"),
            (None, Some(editor)) => editor,
            (None, None) => return tail.replacen(" ·", "", 1),
        };
        let path = editor.buffer().path();
        let path = path
            .strip_prefix(self.tree.root())
            .unwrap_or(path)
            .display();
        if let Some(view) = self.pdf(editor.buffer().path()) {
            let pages = view.document.pages.len();

            return format!(" {path} · стр. {} из {pages}{tail}", view.current + 1);
        }
        if !editor.buffer().is_supported() {
            let view = self.picture_view(editor.buffer().path());
            let percent = self.picture_zoom().map(|zoom| zoom.scale * 100.0);
            let size = view.map_or(String::new(), |view| {
                let percent = percent.map_or(String::new(), |percent| format!(" · {percent:.0}%"));
                let video =
                    (view.video.as_ref()).map_or(String::new(), |info| format!(" · {info}"));
                let picture = &view.picture;
                format!(" · {}x{}{video}{percent}", picture.width, picture.height)
            });

            return format!(" {path}{size}{tail}");
        }

        format!(
            " {path}{} · {}:{} · строк: {}{tail}",
            if editor.is_dirty() {
                " · не сохранён"
            } else {
                ""
            },
            editor.cursor().line + 1,
            editor.cursor().column + 1,
            editor.buffer().line_count(),
        )
    }

    /// Выполняет решение `Guard`: пишет все файлы с несохранёнными правками в фоновом потоке
    /// или закрывает окно.
    fn follow(&mut self, next: Next, event_loop: &ActiveEventLoop) {
        match next {
            Next::Save => {
                self.begin(Work::Saving);
                let only = self.save_only.clone();
                let chosen = |editor: &Editor| {
                    only.as_ref()
                        .is_none_or(|path| editor.buffer().path() == path)
                };
                let dirty =
                    (self.tabs.iter_mut()).filter(|editor| editor.is_dirty() && chosen(editor));
                let jobs: Vec<_> = dirty
                    .map(|editor| {
                        let known = self.stamps.get(editor.buffer().path()).copied();

                        (editor.snapshot(), editor.state(), known)
                    })
                    .collect();
                let proxy = self.proxy.clone();
                self.saver = Some(thread::spawn(move || {
                    let write = |(snapshot, state, known): (Snapshot, u64, Option<Stamp>)| {
                        let path = snapshot.path().to_owned();
                        let now = files::stamp(&path);
                        // Файл на диске не тот, что редактор читал или писал: запись затёрла бы
                        // чужие изменения. Отметка обновляется, и повторное сохранение пишет.
                        let saved = if now.is_some() && known.is_some() && now != known {
                            Err(format!(
                                "{} изменён на диске вне редактора: Ctrl+S ещё раз запишет поверх",
                                path.display()
                            ))
                        } else {
                            save::write(&snapshot).map(|()| state).map_err(|error| {
                                format!("не удалось сохранить {}: {error}", path.display())
                            })
                        };
                        let _ = proxy.send_event(Event::Stamped(path.clone(), files::stamp(&path)));

                        (path, saved)
                    };
                    let saved = jobs.into_iter().map(write).collect();
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Saved(saved));
                }));
            }
            Next::Exit => {
                self.keep(true);
                event_loop.exit();
            }
            Next::Stay => {}
        }
    }

    /// Началась фоновая работа: её подпись стоит в строке статуса, пока не придёт её событие.
    /// Открывается файл: клавиши правки ждут его вкладку, а не правят прежнюю.
    pub(super) fn opening(&self) -> bool {
        self.busy.contains(&Work::Opening)
    }

    fn begin(&mut self, work: Work) {
        self.busy.push(work);
        self.redraw();
    }

    /// Показывает сообщение в строке статуса до следующего действия и пишет его в лог.
    fn say(&mut self, notice: String) {
        log!("сообщение: {notice}");
        self.notice = Some(notice);
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }

    /// Применяет настройки из вкладки `index` с их файлом: записан ровно её текст.
    fn configure(&mut self, index: usize) {
        let mut text = Vec::new();
        // Запись в память не отказывает.
        let _ = self.tabs[index].snapshot().write_to(&mut text);
        let (settings, problems) = settings::parse(&String::from_utf8_lossy(&text));
        self.adopt(settings, problems);
    }

    /// Применяет настройки; первая из строк `problems` о том, что в них не разобрано,
    /// показывается в строке статуса.
    fn adopt(&mut self, settings: settings::Settings, problems: Vec<String>) {
        let checks = (self.settings.checks.clone(), self.settings.whole_project);
        self.settings = settings.clone();
        // Проверки или их область сменились: замечания собираются заново.
        if checks != (settings.checks.clone(), settings.whole_project) {
            self.checked.clear();
            self.remerge_all();
            self.check_scope();
        }
        self.painter.set_theme(settings.theme);
        self.split.zoom = settings.zoom;
        self.gitlab = settings.gitlab;
        self.claude = settings.claude;
        if std::mem::replace(&mut self.commands, settings.servers.clone()) != settings.servers {
            // Команды из настроек сменились: серверы готовятся заново.
            self.provided.clear();
        }
        self.retire(&settings.languages);
        if std::mem::replace(&mut self.languages, settings.languages) != settings.languages {
            // Выключенный язык теряет цвета, включённый разбирается и получает свой сервер.
            (0..self.tabs.len()).for_each(|index| self.highlight(index));
            let open: Vec<_> = (0..self.tabs.len())
                .filter_map(|index| self.language(index))
                .collect();
            open.into_iter().for_each(|language| self.warm(language));
        }
        for problem in problems.iter().skip(1) {
            log!("{problem}");
        }
        match problems.into_iter().next() {
            Some(problem) => self.say(problem),
            None => self.redraw(),
        }
    }

    /// Язык, которым подсвечивается вкладка `index`: он включён в настройках, а файл не больше
    /// порога.
    fn language(&self, index: usize) -> Option<Language> {
        let buffer = self.tabs[index].buffer();
        let language =
            Language::of(buffer.path()).filter(|language| self.languages[language.module()]);

        language.filter(|language| buffer.len_bytes() <= language.limit())
    }

    /// Просит поток подсветки разобрать текст вкладки `index`; цвета приходят событием
    /// `Colored`. Файл выключенного языка и файл больше порога остаются без цветов.
    fn highlight(&mut self, index: usize) {
        // Предпросмотр справа (Markdown, таблица) разбирается в фоне по каждому новому тексту.
        let path = self.tabs[index].buffer().path();
        if Language::of(path) == Some(Language::Markdown) || paint::is_table(path) {
            let buffer = self.tabs[index].buffer();
            let ask = (buffer.path().to_owned(), buffer.snapshot());
            let proxy = self.proxy.clone();
            let queue = self
                .blocks_queue
                .get_or_insert_with(|| crate::preview::worker(proxy));
            let _ = queue.send(ask);
        }
        let buffer = self.tabs[index].buffer();
        let Some(language) = self.language(index) else {
            let colors =
                (self.parsed.get_mut(buffer.path())).and_then(|parsed| parsed.colors.take());
            if colors.is_some() && index == self.active {
                self.painter.tint(None);
                self.redraw();
            }
            return;
        };
        let text = buffer.snapshot();
        let sent = (self.syntax.as_ref()).map(|syntax| syntax.send(Request { language, text }));
        if sent.is_some_and(|sent| sent.is_err()) {
            // Поток завершён паникой: она уже в логе. Новые просьбы не шлются, а прежние цвета
            // гаснут: без него они разошлись бы с текстом.
            self.syntax = None;
            self.parsed
                .values_mut()
                .for_each(|parsed| parsed.colors = None);
            self.painter.tint(None);
            self.say("поток подсветки синтаксиса остановился: подробности в логе".into());
        }
        self.tell_server(index);
        self.check_soon(index);
    }

    /// Цвета подсветки файла `path`. Ответ для текста, уже изменённого, тоже применяется: он
    /// ближе к тексту, чем прежние цвета, а за ним идёт ответ для нынешнего.
    fn colored(&mut self, path: PathBuf, colored: Result<syntax::Parsed, String>) {
        // Вкладку закрыли, язык выключили или файл перерос порог, пока текст разбирался.
        let Some(index) = self
            .tab_of(&path)
            .filter(|&index| self.language(index).is_some())
        else {
            return;
        };
        match colored {
            Ok(syntax::Parsed {
                colors,
                folds,
                contracts,
                heirs,
            }) => {
                let parsed = self.parsed.entry(path.clone()).or_default();
                parsed.heirs = heirs;
                parsed.foldable = Arc::new(folds);
                parsed.contracts = Arc::new(contracts);
                parsed.plain = Some(Arc::new(colors));
                self.resolve(&path);
                self.retint(&path, index);
            }
            Err(error) => self.say(error),
        }
    }

    /// Семантические токены файла `file` в состоянии текста `revision` пришли от сервера.
    pub(super) fn tokens_arrived(
        &mut self,
        file: PathBuf,
        revision: u64,
        tokens: Vec<crate::semantic::Token>,
    ) {
        let Some(index) = self.tab_of(&file) else {
            return;
        };
        let lines = self.tabs[index].buffer().line_count();
        self.parsed.entry(file.clone()).or_default().tokens = Some((revision, lines, tokens));
        self.retint(&file, index);
    }

    /// Цвета вкладки `index`: подсветка грамматики, а поверх неё семантические токены. Пока
    /// ответ о новом тексте не пришёл, остаются прежние токены, если строк столько же: иначе
    /// цвета сервера мигали бы на каждую букву.
    fn retint(&mut self, path: &Path, index: usize) {
        let Some(parsed) = self.parsed.get_mut(path) else {
            return;
        };
        let Some(plain) = &parsed.plain else {
            return;
        };
        let buffer = self.tabs[index].buffer();
        let fresh = (parsed.tokens.as_ref()).filter(|(revision, lines, _)| {
            *revision == buffer.revision() || *lines == buffer.line_count()
        });
        let colors = match fresh {
            Some((_, _, tokens)) => Arc::new(crate::semantic::overlay(plain, tokens, |line| {
                buffer.line(line, 0..buffer.line_len(line))
            })),
            None => Arc::clone(plain),
        };
        parsed.colors = Some(Arc::clone(&colors));
        if index == self.active {
            self.painter.tint(Some(colors));
            self.redraw();
        }
    }

    fn is_dirty(&self) -> bool {
        self.tabs.iter().any(Editor::is_dirty)
    }

    fn check(&mut self, result: Outcome, event_loop: &ActiveEventLoop) {
        if let Err(error) = result {
            self.error.get_or_insert(error);
            event_loop.exit();
        }
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let result = self.open(event_loop);
        self.check(result, event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let done = match &event {
            Event::Loaded(_) => Some(Work::Opening),
            Event::Tuned(_) => Some(Work::Tuning),
            Event::Listed(..) => Some(Work::Listing),
            Event::Saved(_) => Some(Work::Saving),
            Event::Chosen(_) => Some(Work::Choosing),
            Event::Viewed(_) => Some(Work::Viewing),
            Event::Switched(_) => Some(Work::Switching),
            Event::Connected(_) => Some(Work::Connecting),
            Event::Found(..) | Event::Files(_) | Event::Chats(_) => Some(Work::Searching),
            _ => None,
        };
        if let Some(at) = done.and_then(|done| self.busy.iter().position(|&work| work == done)) {
            self.busy.remove(at);
            self.redraw();
        }
        match event {
            Event::Loaded(Ok(buffer)) => self.show(buffer),
            Event::Listed(dir, Ok(entries)) => {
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
            Event::Loaded(Err(message)) => {
                // Файл, ради места в котором его открывали, не открылся.
                self.landing = None;
                // Чат, стенограмма которого не открылась, без вкладки не работает.
                let lost = self
                    .chats
                    .keys()
                    .filter(|script| self.tab_of(script).is_none());
                let lost: Vec<_> = lost.cloned().collect();
                for script in &lost {
                    self.hang_up(script);
                }
                return self.say(message);
            }
            Event::Listed(_, Err(message)) | Event::Failed(message) => {
                return self.say(message);
            }
            Event::Pasted(pasted) => return self.pasted(pasted),
            Event::Recent(recent) => self.recent = recent,
            Event::Chosen(chosen) => return self.chosen(chosen),
            Event::Found(id, found) => return self.found(id, found),
            Event::Grepped(id, lines, more, guess) => return self.grepped(id, lines, more, guess),

            Event::Checked(checked) => return self.checked(checked),
            Event::Informed(id, info) => return self.informed(id, info),
            Event::Files(files) => return self.files(files),
            Event::Blamed(path, lines) => return self.blamed(path, lines),
            Event::Resumed(dirs, tabs, shown) => return self.resume(dirs, tabs, shown),
            Event::Tuned(written) => return self.tuned(written),
            Event::Parented(file, interface, parent) => {
                self.parents.insert((file.clone(), interface), Some(parent));
                self.raise(&file);
            }
            Event::Chats(chats) => return self.listed(chats),
            Event::Chat(script, told) => return self.chatted(&script, told),
            Event::Provided(module, command) => return self.provided(module, command),
            Event::Served(id, message) => return self.served(id, message),
            Event::Stopped(id) => return self.stopped(id),
            Event::Branches(names) => return self.branched(names),
            Event::Heads(head, locals) => {
                (self.head, self.local_names) = (head, locals);
                let asking = self
                    .prompt
                    .as_ref()
                    .is_some_and(|prompt| prompt.ask == Ask::Checkout);
                if asking {
                    self.refresh();
                }
            }
            Event::Switched(switched) => {
                // Файлы под вкладками и деревом сменились вместе с веткой.
                self.sync();
                self.heads();
                return match switched {
                    Ok(name) => self.say(format!("ветка: {name}")),
                    Err(error) => self.say(error),
                };
            }
            Event::Step(step) => self.viewing = self.viewing.map(|_| step),
            Event::Viewed(Ok((root, base, label))) => {
                self.viewing = None;
                self.redraw();
                return self.launch(root, base, Some(label));
            }
            Event::Viewed(Err(error)) => {
                self.viewing = None;
                return self.say(error);
            }
            Event::Connected(report) => self.report = report.lines().map(str::to_owned).collect(),
            // Без изменений список не заменяет дерево файлов.
            Event::Reviewed(hits) => return self.reviewed(hits),
            Event::Changed(path, lines) => return self.marked(path, lines),
            Event::Stamped(path, stamp) => {
                match stamp {
                    Some(stamp) => self.stamps.insert(path, stamp),
                    None => self.stamps.remove(&path),
                };
                return;
            }
            Event::Pictured(path, Ok(picture)) => {
                // Вкладка этого файла встаёт следом: картинку ей отдаёт `settle`.
                let view = view::PictureView::new(picture);
                self.views.insert(path, view::View::Picture(view));
            }
            Event::Pictured(path, Err(error)) => {
                return self.say(format!("{}: {error}", path.display()));
            }
            Event::PdfOpened(path, Ok(document)) => {
                let view = pdfview::PdfView::new(document);
                self.views.insert(path, view::View::Pdf(Box::new(view)));
                return self.redraw();
            }
            Event::PdfOpened(path, Err(error)) => {
                return self.say(format!("{}: {error}", path.display()));
            }
            Event::PdfPage(path, page, width, picture) => {
                return self.pdf_page(&path, page, width, picture);
            }
            Event::ArchiveOpened(path, format) => {
                let view = archives::ArchiveView {
                    format,
                    listing: None,
                    scroll: scroll::List::default(),
                    unpacking: false,
                    target: None,
                };
                self.views.insert(path, view::View::Archive(view));
                return self.redraw();
            }
            Event::ArchiveListed(path, listing, target) => {
                if let Some(view) = self.archive_mut(&path) {
                    (view.listing, view.target) = (Some(listing), Some(target));
                }
                return self.redraw();
            }
            Event::Unpacked(path, done, next) => return self.unpacked(path, done, next),
            Event::Preview(path, ready) => {
                if self.tab_of(&path).is_some() {
                    self.parsed.entry(path).or_default().preview = Some(ready);
                }
                return self.redraw();
            }
            Event::Video(path, info) => {
                if let Some(view) = self.picture_view_mut(&path) {
                    view.video = Some(info);
                }
                return self.redraw();
            }
            Event::Disk(paths, lost) => return self.disk_changed(paths, lost),
            Event::Rechecked(path, state, outcome) => return self.rechecked(path, state, outcome),
            Event::Restored(Ok(buffer), state, stamp) => {
                return self.reloaded(buffer, state, stamp, true);
            }
            Event::Restored(Err(error), ..) => return self.say(error),
            Event::Favicon(picture) => {
                self.painter.favicon(picture);
                return self.redraw();
            }

            Event::Filed(Ok(filed)) => return self.filed(filed),
            Event::Filed(Err(error)) => return self.say(error),
            Event::Colored(path, colored) => return self.colored(path, colored),
            Event::Saved(saved) => {
                let (mut failure, mut failed) = (None, 0);
                for (path, saved) in saved {
                    match (saved, self.tab_of(&path)) {
                        (Ok(state), Some(index)) => {
                            self.tabs[index].apply(Command::Saved(state));
                            log!("записан {}", path.display());
                            // Записанный текст и есть файл на диске: вопрос о нём снят.
                            self.disk.remove(&path);
                            self.check_soon(index);
                            self.blame(index);
                            // Правка, набранная за время записи, на диск не попала:
                            // настройки применит её сохранение.
                            let written = !self.tabs[index].is_dirty();
                            if written && settings::path().as_deref() == Some(&path) {
                                self.configure(index);
                            }
                        }
                        // Вкладку закрыли, пока файл писался.
                        (Ok(_), None) => {}
                        (Err(error), _) => {
                            log!("{error}");
                            failed += 1;
                            failure.get_or_insert(error);
                        }
                    }
                }
                // Отказ назван по первому файлу; остальные сосчитаны, чтобы повторное
                // сохранение не затёрло их молча.
                let failure = failure.map(|failure| match failed {
                    1 => failure,
                    _ => format!("{failure}; не записано файлов: {failed}"),
                });
                let next = self.guard.saved(failure, self.is_dirty());
                self.follow(next, event_loop);
            }
        }
        self.redraw();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.chooser.close();
        if let Some(saver) = self.saver.take() {
            let _ = saver.join();
        }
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
        self.keep(false);
        // Отложенная запись состояния будит цикл один раз, когда выйдет её срок.
        let due = self.keep_due.then(|| self.kept_at + welcome::KEEP);
        let due = due.into_iter().chain(self.timers()).min();
        // Знак фоновой работы вращается, пока она идёт, что бы ни было на экране.
        self.busy_since = match self.busy.is_empty() {
            true => None,
            false => self.busy_since.or(Some(Instant::now())),
        };
        let spin = self.spin();
        if let (Some((frame, _)), Some(surface)) = (spin, &self.surface)
            && self.spun != Some(frame)
        {
            surface.window().request_redraw();
        }
        let spin = spin.map(|(_, next)| next);
        // Анимация картинки: кадр сменился - нужен кадр окна; проснуться к следующей смене.
        let shown = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path().to_owned());
        let frame = shown.and_then(|path| self.frame_now(&path));
        if let (Some((frame, _)), Some(surface)) = (frame, &self.surface)
            && self.shown_frame != Some(frame)
        {
            surface.window().request_redraw();
        }
        let animation = frame.map(|(_, left)| Instant::now() + left);
        let spin = spin.into_iter().chain(animation).min();
        let text = (self.tabs.get(self.active)).filter(|editor| editor.buffer().is_supported());
        let (Some(surface), Some(_)) = (&self.surface, text) else {
            // Без текста на экране мигать нечему: прошлое время пробуждения крутило бы цикл.
            return event_loop.set_control_flow(
                spin.into_iter()
                    .chain(due)
                    .min()
                    .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
            );
        };
        let now = Instant::now();
        let elapsed = now - self.blinked;
        // Время, с которого полоса прокрутки гаснет, если её не держит указатель.
        let fade = self
            .scrolled
            .filter(|_| !self.hovered && self.grabbed.is_none())
            .map(|at| at + BAR_HOLD);
        // Пока клавиши у панели файлов, курсор не рисуется и не мигает.
        let blinking = self.focused && !self.browsing;
        let shown = !self.browsing && caret(self.focused, elapsed);
        if shown != self.caret || fade.is_some_and(|at| at <= now) {
            surface.window().request_redraw();
        }
        // Пробуждение к следующей смене фазы мигания и к началу угасания полосы прокрутки.
        // Наступившее время не ставится: если кадры не идут, цикл крутился бы без остановки.
        let phases = elapsed.as_millis() / BLINK.as_millis() + 1;
        let blink = blinking.then(|| self.blinked + BLINK * phases as u32);
        let wake = blink
            .into_iter()
            .chain(fade.filter(|&at| at > now))
            .chain(spin)
            .chain(due)
            .min();
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                let next = self.guard.close(self.is_dirty());
                self.follow(next, event_loop);
                self.redraw();
            }
            WindowEvent::RedrawRequested => {
                let scrolling = self.drag_scroll(Instant::now());
                let result = self.draw();
                self.check(result, event_loop);
                // После кадра: место под указателем ищется по нарисованным строкам.
                self.drag();
                if scrolling && let Some(surface) = &self.surface {
                    surface.window().request_redraw();
                }
            }
            // Над списком окошка поиска по проекту колесо листает список; над предпросмотром
            // оно листает редактор, как обычно: показанная вкладка - это и есть предпросмотр.
            WindowEvent::MouseWheel { delta, phase, .. }
                if self.grepping() && self.zone == Zone::Pane && !self.over_peek() =>
            {
                let wheel = self.wheel(delta, phase);
                let (count, page) = (self.grep.lines.len(), self.finder_page());
                if self.grep.scroll.wheel(wheel, count, page) {
                    self.redraw();
                }
            }
            // Над длинным всплывающим списком колесо листает его.
            WindowEvent::MouseWheel { delta, phase, .. }
                if self
                    .menu
                    .as_ref()
                    .is_some_and(|menu| menu.rows.len() > menu::FEW) =>
            {
                let wheel = self.wheel(delta, phase);
                if let Some(menu) = &mut self.menu
                    && menu.scroll.wheel(wheel, menu.rows.len(), menu::FEW)
                {
                    self.redraw();
                }
            }
            // Над окошком поиска файла или символа колесо листает его список.
            WindowEvent::MouseWheel { delta, phase, .. }
                if self.listing_modal() && self.zone == Zone::Pane =>
            {
                let wheel = self.wheel(delta, phase);
                let (count, page) = (self.hits.len(), self.finder_page());
                if self.hits_scroll.wheel(wheel, count, page) {
                    self.redraw();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } if self.zone == Zone::Panel => {
                self.roll(delta, phase);
            }
            WindowEvent::MouseWheel { delta, phase, .. } if self.zone == Zone::Tabs => {
                self.roll_tabs(delta, phase);
            }
            // Над картинкой колесо и тачпад меняют масштаб вокруг указателя.
            WindowEvent::MouseWheel { delta, phase, .. }
                if self.zone == Zone::Pane
                    && self.tabs.get(self.active).is_some_and(|editor| {
                        self.picture_view(editor.buffer().path()).is_some()
                    }) =>
            {
                if let Wheel::Push(lines) | Wheel::Drag(lines) = self.wheel(delta, phase) {
                    self.zoom_wheel(lines);
                }
            }
            // Над архивом колесо листает список его файлов.
            WindowEvent::MouseWheel { delta, phase, .. }
                if self.zone == Zone::Pane && self.shown_archive().is_some() =>
            {
                let wheel = self.wheel(delta, phase);
                if self.archive_wheel(wheel) {
                    self.redraw();
                }
            }
            // Над PDF колесо листает страницы.
            WindowEvent::MouseWheel { delta, phase, .. }
                if self.zone == Zone::Pane && self.shown_pdf().is_some() =>
            {
                let wheel = self.wheel(delta, phase);
                if self.pdf_wheel(wheel) {
                    self.redraw();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                // Текст сдвинется под указателем: подсказка о слове уже не о том.
                self.hide_info();
                let (Some(surface), Some(editor)) = (&self.surface, self.tabs.get_mut(self.active))
                else {
                    return;
                };
                let (window, now) = (surface.window(), Instant::now());
                let scale = scale(window, self.split);
                let sideways = self.modifiers.shift_key();
                match delta {
                    // Колесо вбок двигает по горизонтали; с Shift туда же идёт и обычное колесо.
                    MouseScrollDelta::LineDelta(across, along) => {
                        let (across, along) = if sideways {
                            (across + along, 0.0)
                        } else {
                            (across, along)
                        };
                        if along != 0.0 {
                            self.scroller.push(-f64::from(along) * WHEEL_LINES, now);
                            window.request_redraw();
                        }
                        if across != 0.0 {
                            self.sideways.push(-f64::from(across) * WHEEL_LINES, now);
                            window.request_redraw();
                        }
                    }
                    // Жест идёт по той оси, по которой пальцы сдвинулись дальше.
                    MouseScrollDelta::PixelDelta(pixels)
                        if phase != TouchPhase::Ended && pixels.x.abs() > pixels.y.abs() =>
                    {
                        let cell = f64::from(self.painter.cell_width(scale));
                        self.sideways.stop();
                        if self.slide(-pixels.x * TOUCHPAD_SPEED / cell) {
                            self.redraw();
                        }
                    }
                    MouseScrollDelta::PixelDelta(_) => {
                        let wheel = scroll::wheel(delta, phase, paint::line_height(scale) as f64);
                        let scroll = |lines| editor.apply(Command::Scroll(lines));
                        if self.scroller.feed(wheel, now, scroll) {
                            window.request_redraw();
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(event, event_loop);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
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
                let Some(surface) = &self.surface else {
                    return;
                };
                let window = surface.window();
                if self.resizing {
                    let scale = f64::from(scale(window, self.split));
                    let half = (f64::from(window.inner_size().width) / scale / 2.0) as f32;
                    self.split.panel = ((position.x / scale) as f32).min(half).max(PANEL_MIN);
                    window.request_redraw();
                }
                // Граница предпросмотра Markdown идёт за указателем: от 15 до 85% места.
                if self.sizing {
                    let layout = layout(window, self.split);
                    let (left, right) = (
                        layout.pane.left as f64,
                        (layout.preview.left + layout.preview.width) as f64,
                    );
                    let share = ((right - position.x) / (right - left).max(1.0)) as f32;
                    self.split.share = share.clamp(0.15, 0.85);
                    window.request_redraw();
                }
                self.mouse = position;
                self.point();
                if let Some(grip) = self.grabbed {
                    self.pull(grip);
                } else if !self.dragging {
                    self.hover(self.over_bar());
                    self.aim();
                    self.point_link();
                    self.menu_hover();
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
                (self.dragging, self.grabbed, self.resizing) = (false, None, false);
                self.hover(false);
                // Подсветка гаснет, когда указатель ушёл из окна.
                if matches!(self.zone, Zone::Title(Some(_))) || self.hot != paint::Hover::Nothing {
                    (self.zone, self.hot) = (Zone::Pane, paint::Hover::Nothing);
                    self.painter.hover(self.hot);
                    self.redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: button @ (MouseButton::Back | MouseButton::Forward),
                ..
            } => self.travel(button == MouseButton::Back),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } if self.zone == Zone::Pane && self.setup.is_none() => self.open_menu(),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                // Окошко поиска по проекту забирает нажатия на себе; нажатие мимо закрывает
                // его и срабатывает как обычное.
                // Нажатие в поле ввода окошка ставит в нём курсор.
                if pressed && self.input_click() {
                    return;
                }
                if pressed && self.grepping() && self.grep_click() {
                    return;
                }
                if pressed && self.findbar_click() {
                    return;
                }
                if pressed && self.list_click() {
                    return;
                }
                if pressed && self.archive_click() {
                    return;
                }
                if pressed && self.thumb_click() {
                    return;
                }
                if pressed && self.picture_press() {
                    return;
                }
                // Щелчок мимо открытого списка закрывает его и срабатывает как обычный.
                if pressed && self.menu.is_some() && self.menu_click() {
                    return;
                }
                if !pressed && self.panning.take().is_some() {
                    self.aim();
                }
                if !pressed {
                    self.input_drag = false;
                    self.peek_release();
                    self.sizing = false;
                }
                if !pressed && std::mem::take(&mut self.resizing) {
                    return;
                }
                let question = self.question().is_some();
                match self.zone {
                    Zone::Edge(direction) if pressed => return self.resize_window(direction),
                    // Предпросмотр нажатий не принимает: его правят в тексте слева. Отпускание над
                    // ним проходит дальше и заканчивает протяжку выделения и ползунка.
                    Zone::Aside if pressed => return,
                    Zone::AsideGrip if pressed => return self.sizing = true,
                    Zone::Title(button) if pressed => return self.title_press(button, event_loop),
                    Zone::Grip if pressed => return self.resizing = true,
                    Zone::Panel if pressed => return self.pick(),
                    Zone::Tabs if pressed => return self.tab(),
                    Zone::Pane if pressed && self.setup.is_some() => return self.setup_click(),
                    Zone::Pane if pressed && self.is_welcome() => return self.greet_click(),
                    // Пока на экране вопрос о файле, текст под ним не нажимается.
                    Zone::Pane if pressed && question => {
                        if let paint::Hover::Question(button) = self.hot {
                            self.answer(button, event_loop);
                        }
                        return;
                    }
                    Zone::Pane if pressed => self.focus(false),
                    _ => {}
                }
                if pressed && self.zone == Zone::Pane && self.mark_click() {
                    return;
                }
                if pressed {
                    // Полоса могла появиться или пропасть под неподвижным указателем.
                    self.hover(self.over_bar());
                }
                if pressed && self.hovered {
                    self.clicked = None;
                    self.grab();
                } else if self.grabbed.take().is_some() {
                    self.hover(self.over_bar());
                    self.aim();
                } else {
                    self.dragging = pressed && self.click();
                }
            }
            _ => {}
        }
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

/// Высота области текста в окне, в пикселях: всё, что выше строки статуса, включая неполную
/// нижнюю строку - по ней можно кликнуть, и автопрокрутка с неё не начинается.
fn text_height(window: &Window, split: Split) -> f64 {
    paint::text_height(pane(window, split).height, scale(window, split)) as f64
}

/// Масштаб интерфейса: масштаб окна, умноженный на размер шрифта из настроек.
fn scale(window: &Window, split: Split) -> f32 {
    window.scale_factor() as f32 * split.zoom
}

fn layout(window: &Window, split: Split) -> paint::Layout {
    let size = window.inner_size();

    paint::layout(
        size.width as usize,
        size.height as usize,
        scale(window, split),
        split.panel,
        split.tab_rows,
        split.blame,
        if split.preview { split.share } else { 0.0 },
    )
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
/// границ файла (последняя строка - `last`), и ещё настолько, чтобы строка `line` была видна целиком.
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
    let mut app = App {
        painter: Painter::new(),
        clipboard: None,
        pasting: None,
        notice: problems.into_iter().next(),
        syntax: Some(syntax::start(proxy.clone())),
        views: HashMap::new(),
        panning: None,
        shown_frame: None,
        stamps: HashMap::new(),
        blames: HashMap::new(),
        base,
        label,
        viewing: None,
        reviewed_files: 0,
        reviewed: HashSet::new(),
        listing_review: false,
        busy_since: None,
        spun: None,
        changes: HashMap::new(),
        services: HashMap::new(),
        commands: settings.servers.clone(),
        indexed: None,
        wish: None,
        link: None,
        parsed: HashMap::new(),
        blocks_queue: None,
        parents: HashMap::new(),
        session_read: false,
        written: Vec::new(),
        kept_at: Instant::now(),
        keep_due: false,
        unfold: HashSet::new(),
        resumed: None,
        back: Vec::new(),
        forward: Vec::new(),
        traveling: false,
        hovering: None,
        provided: HashMap::new(),
        providing: HashSet::new(),
        settings: settings.clone(),
        setup: None,
        report: Vec::new(),
        menu: None,
        title_clicked: None,
        input_drag: false,
        input_clicked: None,
        watcher: None,
        markdown: true,
        sizing: false,
        disk: HashMap::new(),
        answer_at: 0,
        save_only: None,
        hot: paint::Hover::Nothing,
        pointing: false,
        problems: HashMap::new(),
        served: HashMap::new(),
        checked: HashMap::new(),
        check_queue: None,
        underlined: HashMap::new(),
        phrased: None,
        broken: Arc::default(),
        check_generation: 0,
        check_seen: HashMap::new(),
        check_at: None,
        tip: None,
        lingering: None,
        linger_id: 0,
        linger_at: None,
        info: None,
        infos: HashMap::new(),
        menu_at: None,
        chats: HashMap::new(),
        permits: VecDeque::new(),
        claude: settings.claude.clone(),
        gitlab: settings.gitlab.clone(),
        branch_names: Vec::new(),
        head: String::new(),
        local_names: Vec::new(),

        pasting_prompt: false,
        blaming: false,
        languages: settings.languages,
        busy: Vec::new(),
        prompt: None,
        hits: Vec::new(),
        hit: 0,
        hits_scroll: List::default(),
        listing: false,
        found: Arc::default(),
        searched: 0,
        grepped: 0,
        grep: grep::Grep::default(),
        files: Vec::new(),
        landing: None,
        target: PathBuf::new(),
        doomed: None,
        surface: None,
        tabs: Vec::new(),
        active: 0,
        tree: Tree::new(PathBuf::new()),
        recent: Vec::new(),
        picked: 0,
        chooser: Chooser::default(),
        choosing: false,
        split: Split {
            panel: 0.0,
            tab_rows: 1,
            zoom: settings.zoom,
            blame: 0.0,
            preview: false,
            share: 0.5,
        },
        kept: PANEL_WIDTH,
        resizing: false,
        browsing: false,
        tab_top: 0,
        tabs_drag: 0.0,
        scroller: Scroller::new(Instant::now()),
        peek_at: None,
        sideways: Scroller::new(Instant::now()),
        tree_glide: Scroller::new(Instant::now()),
        shown: 0.0,
        scrolled: None,
        hovered: false,
        grabbed: None,
        mouse: PhysicalPosition::default(),
        pointer: PhysicalPosition::default(),
        zone: Zone::Pane,
        icon: CursorIcon::Text,
        dragging: false,
        dragged: None,
        modifiers: ModifiersState::empty(),
        focused: false,
        blinked: Instant::now(),
        caret: true,
        clicked: None,
        clicks: 0,
        guard: Guard::default(),
        saver: None,
        proxy,
        error: None,
    };
    app.painter.set_theme(settings.theme);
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
