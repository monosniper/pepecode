//! Сообщения `Files`: проект, чтение каталогов, ввод дерева.

use std::path::PathBuf;

use pepe_core::Entry;
use pepe_ui::keys::{Act, Mods};

use crate::app::ask::{Asker, Message, Ticket};
use crate::editor::scroll::WheelInput;
use crate::files::Files;
use crate::paint::{HeadSpot, Zone};

/// Сообщение дереву файлов.
#[derive(Debug)]
pub(crate) enum FilesMsg {
    /// Прочитать каталог `dir`; `quiet` - сверка, о которой не просили: без знака работы,
    /// нечитаемый каталог - пустой.
    List { dir: PathBuf, quiet: bool },
    /// Каталог прочитан потоком: `seq` - номер чтения, `loud` - чтение начинало знак работы.
    Listed {
        dir: PathBuf,
        seq: u64,
        entries: Result<Vec<Entry>, String>,
        loud: bool,
    },
    /// Открыть проект с этим корнем.
    OpenProject(PathBuf),
    /// Слежка за диском запущена (окно открыто).
    Watch(crate::platform::Watcher),
    /// Правая кнопка на строке дерева `row` у точки окна `at`: меню строки.
    Menu { row: usize, at: (f64, f64) },
    /// Нажата кнопка шапки `spot`, `at` - середина её низа в точках окна.
    Head { spot: HeadSpot, at: (f64, f64) },
    /// Действие дерева (клавиша слоя `Tree`, пункт меню дерева): шаг по строкам, раскрытие,
    /// открытие; над выбранным - создать, переименовать, убрать в корзину, скопировать, вырезать,
    /// вставить, отменить и повторить действие с файлами, скопировать путь.
    Step(Act),
    /// Левая кнопка нажата на строке `row` с `mods` в точке окна `at`.
    Press {
        row: usize,
        mods: Mods,
        at: (f64, f64),
    },
    /// Указатель в точке окна `at` над строкой `over` и частью окна `zone` при нажатых строках
    /// (`copy` - с Ctrl).
    Pull {
        at: (f64, f64),
        over: Option<usize>,
        zone: Zone,
        copy: bool,
    },
    /// Левая кнопка отпущена (`copy` - с Ctrl): нажатая строка или протянутые строки.
    Release { copy: bool },
    /// Протяжка строк отменена: ничего не переносится.
    CancelDrag,
    /// Колесо или тачпад над деревом.
    Wheel(WheelInput),
    /// Показать в дереве каталог или файл проекта.
    ShowInTree(PathBuf),
    /// Выделить все строки.
    MarkAll,
    /// Перечитать ближайший показанный каталог над путём.
    Reread(PathBuf),
    /// Выбрать пути в дереве, когда они появятся.
    Choose(Vec<PathBuf>),
    /// На месте дерева список строки ввода (`true`) или снова дерево.
    Listing(bool),
    /// Ответ `FileOps`, есть ли что вставить.
    Answered(Ticket, crate::app::Answer),
    /// Часть сеанса: раскрытые каталоги.
    Keep { asker: Asker<Files> },
    /// Прошлый сеанс: раскрытые каталоги, спрятана ли панель.
    Resume { dirs: Vec<PathBuf>, hidden: bool },
}

impl Message for FilesMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(FilesMsg::Answered(ticket, answer))
    }
}
