//! Состояние приложения: поля `App`, его создание и общие вопросы к нему.

use std::{
    collections::HashMap,
    error::Error,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    thread::JoinHandle,
    time::{Duration, Instant},
};

use pepe_core::{Cursor, Editor, Tree};
use softbuffer::Surface;
use winit::{event_loop::OwnedDisplayHandle, window::Window};

use crate::app::{Event, Proxy};
use crate::{
    chat::chats,
    chrome::{busy, menu, modal, settings, settings_dialog, status, toggle_buttons},
    editor::{jump, layout, panes, pointer, scroll::Scroller, text_analysis},
    files::{file_ops, save_and_close},
    infra::clipboard::Clipboard,
    lang::{
        checks, code_nav, completion, hover, problems,
        syntax::{self, Request},
    },
    lsp::language_servers,
    paint::{self, Painter, Zone},
    project::session,
    search::prompt,
    vcs, viewers,
};
use layout::Split;
use save_and_close::Guard;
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
/// Ширина колонки авторов строк в пикселях до масштабирования.
const BLAME: f32 = 160.0;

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
    pub(super) fn new(settings: settings::Settings, proxy: Proxy) -> Self {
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

    /// Указатель над самой вкладкой: в области редактора, и её не закрывают окошки поиска,
    /// всплывающий список, вопрос о файле или настройки.
    pub(crate) fn pane_free(&self) -> bool {
        self.mouse.zone == Zone::Pane
            && !self.grepping()
            && !self.listing_modal()
            && self.menu.is_none()
            && self.question().is_none()
            && self.setup.shown.is_none()
    }

    /// Показанная вкладка.
    pub(crate) fn shown_tab(&self) -> Option<&Editor> {
        self.tabs.get(self.active)
    }

    /// Путь файла показанной вкладки.
    pub(crate) fn shown_path(&self) -> Option<&Path> {
        Some(self.shown_tab()?.buffer().path())
    }

    /// Закрывает вкладку файла `path`, если она без правок.
    pub(crate) fn drop_if_clean(&mut self, path: &Path) {
        if let Some(index) = self
            .tab_of(path)
            .filter(|&index| !self.tabs[index].is_dirty())
        {
            self.remove_tab(index);
        }
    }

    /// Высота строки кода в пикселях при нынешнем масштабе; окна ещё нет - 20.
    pub(crate) fn line_px(&self) -> f64 {
        self.pane_frame()
            .map_or(20.0, |(_, scale)| paint::line_height(scale) as f64)
    }

    /// Открывается файл: клавиши правки ждут его вкладку, а не правят прежнюю.
    pub(crate) fn opening(&self) -> bool {
        self.busy.has(Work::Opening)
    }

    pub(crate) fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.tabs.iter().any(Editor::is_dirty)
    }
}
