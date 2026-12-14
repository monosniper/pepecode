//! Сообщения `Texts` и данные его фактов.

use std::{collections::HashMap, ops::Range, path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Change, Command, Cursor, Encoding, Inlay, Snapshot};
use pepe_ui::{keys::Mods, paint::DocBlock};

use crate::app::Place;
use crate::app::ask::{Asker, By, Message, Ticket};
use crate::editor::Texts;
use crate::files::disk::msg::Stamp;
use crate::guard::msg::Scope;
use crate::lang::syntax::Language;

/// Сообщение открытым текстам.
#[derive(Debug)]
pub(crate) enum TextsMsg {
    /// Показать файл `path` с курсором на `at`: открытый - сразу, иначе прочитать.
    Open {
        path: PathBuf,
        at: Option<Aim>,
        how: How,
    },
    /// Закрыть тексты `paths` (вкладки выбрал `Panes`, показанные - последними): без правок -
    /// сразу, с правками - вопрос `Guard`.
    Close { paths: Vec<PathBuf> },
    /// Закрыть открытые из `paths` без вопроса о правках.
    Drop(Vec<PathBuf>),
    /// Закрыть тексты без правок с путём `under` или под ним; открытие предпросмотра этого
    /// пути, ещё не прочитанное, отменяется.
    DropClean { under: PathBuf },
    /// Поток чтения ответил: текст и отметка диска до чтения либо текст ошибки.
    Loaded {
        path: PathBuf,
        read: Result<(Buffer, Option<Stamp>), String>,
    },
    /// Место прошлого закрытия только что открытого текста `path` номера `revision`.
    Place {
        path: PathBuf,
        revision: u64,
        placement: Placement,
    },
    /// Восстановленный после сбоя текст файла `path`: открытый - заменяется, читаемый или
    /// открываемый следом - встаёт вместо прочитанного.
    Rescued { path: PathBuf, text: String },
    /// Команда редактора тексту `on`; область просмотра показанного после неё - по `scroll`.
    /// Отказ: текста нет или номер не нынешний, область закрыта экраном настроек, правка
    /// текста, который не правится (у `At` - с причиной в строке статуса).
    Apply {
        on: On,
        command: Command,
        scroll: ScrollAfter,
    },
    /// Нажатие указателя `clicks`-е подряд в место `at` текста `place` с модификаторами `mods`
    /// (C27 шаг 29): Alt - курсор добавлен или убран, второе - слово с символом `at`, третье -
    /// строка, иначе курсор (Shift - выделение до места).
    Press {
        place: Place,
        at: Cursor,
        clicks: usize,
        mods: Mods,
    },
    /// Шаг протяжки выделения, начатой нажатием в тексте `place`: конец выделения - в место `at`
    /// (C27 шаги 31, 32); указатель за краем текста (`edge`) - сначала прокрутка. `Fact::Caret`
    /// с `CaretCause::Pointer`.
    DragTo {
        place: Place,
        at: Cursor,
        edge: Option<Edge>,
    },
    /// Ползунок полосы прокрутки показанного текста: указатель на высоте `y` от верха области;
    /// `grab` - кнопка зажата (первый раз - ползунок взят в месте нажатия, мимо него - серединой),
    /// иначе ползунок отпущен.
    Thumb { y: f64, grab: bool },
    /// Правая кнопка в показанном тексте у точки области `at`: одинокий курсор без выделения
    /// встаёт на `pointed` (место текста под указателем), меню действий текста у `at`.
    ContextMenu {
        at: (f64, f64),
        pointed: Option<Cursor>,
    },
    /// Подсказки в коде текста `path` номера `revision`. Отказ: текста нет или номер другой.
    Inlays {
        path: PathBuf,
        revision: u64,
        list: Vec<Inlay>,
    },
    /// Докблоки `blocks` текста `path` номера `revision` и что с ними сделать. Отказ: текста
    /// нет или номер другой.
    Blocks {
        path: PathBuf,
        revision: u64,
        blocks: Arc<Vec<DocBlock>>,
        shape: Shape,
    },
    /// Прочитанный с диска `buffer` вместо текста `path`: без `force` - только если номер текста
    /// всё ещё `revision` (правка не обогнала чтение); `Edited` с разрывом.
    Reload {
        path: PathBuf,
        revision: u64,
        buffer: Buffer,
        force: bool,
    },
    /// Путь `path` под вопросом о диске (`hold`) или вопрос снят: правка его текста отклоняется;
    /// обязательство перед `by`, снимается и на его `Reset`.
    Hold { path: PathBuf, hold: bool, by: By },
    /// Снимки текстов с правками из списка (`None` - всех) - заданием записи `Disk`.
    Write(Scope),
    /// Записаны состояния текстов: отметить записанное, `Fact::Saved`.
    Saved(Vec<(PathBuf, u64)>),
    /// Чат дописал `text` в конец стенограммы `path`: текста нет - отброшено.
    Append { path: PathBuf, text: String },
    /// Сдвинуть вбок на `columns` символов текст `path`, показанный в одной из панелей: не левее
    /// начала строк и не правее конца самой длинной строки.
    Slide { path: PathBuf, columns: f64 },
    /// Курсор показанного текста `path` номера `revision` - на `from`, с `to` - выделение до
    /// него; `center` - строка места встаёт в середину; `record` - уход с прежнего места - в
    /// историю; `row` - строка выделения встаёт на эту строку области, сдвиг влево 0.
    Select {
        path: PathBuf,
        revision: u64,
        from: Cursor,
        to: Option<Cursor>,
        center: bool,
        record: bool,
        row: Option<usize>,
    },
    /// Ctrl+C, Ctrl+X, Ctrl+V показанного текста: обмен с буфером `Board`. Отказ: текста нет,
    /// вырезание и вставка в текст, который не правится (с причиной в строке статуса).
    Exchange(Exchange),
    /// Перенос строк показанного текста - противоположный нынешнему. Отказ: текста нет.
    Wrap,
    /// Ответ `Board`: записано, прочитано или отказ.
    Answered(Ticket, crate::app::Answer),
    /// Часть сеанса: кодировки не UTF-8, переключённый перенос, места открытых текстов.
    Keep { asker: Asker<Texts> },
    /// Вкладки прошлого сеанса.
    Resume(TextsResume),
}

/// Вкладки прошлого сеанса: левой (при одной панели - единственной) и правой панели, показанная
/// и показанная в другой, доля левой; кодировки и переключённый перенос.
#[derive(Debug)]
pub(crate) struct TextsResume {
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) sides: Vec<PathBuf>,
    pub(crate) shown: Option<PathBuf>,
    pub(crate) other: Option<PathBuf>,
    pub(crate) share: Option<f32>,
    pub(crate) encodings: HashMap<PathBuf, Encoding>,
    pub(crate) wraps: Vec<(PathBuf, bool)>,
}

/// Обмен с буфером: копия, вырезание (выделения, без него - строк курсоров), вставка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exchange {
    Copy,
    Cut,
    Paste,
}

/// Что сделать с докблоками текста: разложить оформленные по ширине его области (`start` - первая
/// раскладка после открытия: оформляются все, кроме блока под курсором), переключить вид блока с
/// первой строкой, показать все исходным текстом или оформленными.
#[derive(Debug)]
pub(crate) enum Shape {
    Lay { start: bool },
    Toggle(usize),
    Raw(bool),
}

/// Кому команда `Apply`: показанному тексту (ввод), показанному в области предпросмотра поиска
/// по проекту (область - `Cx.measure.peek_area`) или тексту `path` номера `revision`.
#[derive(Debug)]
pub(crate) enum On {
    Shown,
    Peek,
    At { path: PathBuf, revision: u64 },
}

/// Указатель за краем текста при протяжке выделения: точка от левого верха области текста и
/// время шага в секундах - скорость прокрутки растёт с расстоянием до края.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Edge {
    pub(crate) at: (f64, f64),
    pub(crate) seconds: f64,
}

/// Что делать с областью просмотра после команды.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ScrollAfter {
    /// Не трогать.
    Stay,
    /// Сразу сдвинуть так, чтобы курсор был виден.
    Reveal,
    /// Проехать доездом столько строк вместе с курсором.
    Glide(f64),
}

/// Куда встаёт курсор: начало, конец выделения; `utf16` - позиция в строке от языкового
/// сервера; `center` - строка места встаёт в середину экрана.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Aim {
    pub(crate) start: Cursor,
    pub(crate) end: Option<Cursor>,
    pub(crate) utf16: bool,
    pub(crate) center: bool,
}

/// Как показать: в соседней панели; записать уход с показанного места в историю; не писать в
/// историю показ, когда файл прочитается; вкладка предпросмотра поиска; текст, с которым
/// создаётся несуществующий файл.
#[derive(Clone, Debug)]
pub(crate) struct How {
    pub(crate) aside: bool,
    pub(crate) record: bool,
    pub(crate) skip_history: bool,
    pub(crate) peek: bool,
    pub(crate) template: Option<String>,
}

impl Aim {
    /// Курсор на `start` из ответа языкового сервера (`utf16`) или нет, строка - в середину.
    pub(crate) fn center(start: Cursor, utf16: bool) -> Self {
        Aim {
            start,
            end: None,
            utf16,
            center: true,
        }
    }
}

impl Default for How {
    /// Переход в своей панели: уход пишется в историю.
    fn default() -> Self {
        How {
            aside: false,
            record: true,
            skip_history: false,
            peek: false,
            template: None,
        }
    }
}

impl How {
    /// Переход пользователя: `record` - уход пишется в историю, `aside` - в соседнюю панель.
    pub(crate) fn jump(record: bool, aside: bool) -> Self {
        How {
            aside,
            record,
            ..How::default()
        }
    }

    /// Переход по истории или вкладка сеанса: ни уход, ни показ в историю не пишутся.
    pub(crate) fn quiet() -> Self {
        How {
            record: false,
            skip_history: true,
            ..How::default()
        }
    }
}

/// Открытый текст: путь, номер, снимок, язык (`lang::detect`), текст ли, есть ли правки,
/// кодировка.
#[derive(Clone, Debug)]
pub(crate) struct Doc {
    pub(crate) path: PathBuf,
    pub(crate) revision: u64,
    pub(crate) snapshot: Snapshot,
    pub(crate) language: Option<Language>,
    pub(crate) supported: bool,
    pub(crate) dirty: bool,
    pub(crate) encoding: Encoding,
}

impl Doc {
    /// Язык, которым разбирается текст: язык файла, если текст не больше его порога.
    pub(crate) fn parsed_as(&self) -> Option<Language> {
        (self.language).filter(|language| self.snapshot.len_bytes() <= language.limit())
    }
}

/// Сколько последних правок помнит копия текста у держателя.
const KEPT: usize = 4096;

/// Копия открытого текста у держателя (3.5): `Doc` последнего факта о нём и последние правки
/// до него - по ним держатель сдвигает известное о прежних номерах текста.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) doc: Doc,
    changes: Vec<Change>,
}

impl Held {
    pub(crate) fn new(doc: Doc) -> Self {
        Held {
            doc,
            changes: Vec::new(),
        }
    }

    /// Факт `Edited`: копия - новая, правки `changes` продолжают помнящиеся; не продолжают
    /// (разрыв: пустые или от другого номера) - помнящиеся забыты.
    pub(crate) fn edited(&mut self, doc: &Doc, changes: &[Change]) {
        match changes.first() {
            Some(first) if first.from == self.doc.revision => {
                self.changes.extend_from_slice(changes);
                let over = self.changes.len().saturating_sub(KEPT);
                self.changes.drain(..over);
            }
            _ => self.changes.clear(),
        }
        self.doc = doc.clone();
    }

    /// Есть ли правки, без новой ревизии: `Saved` (`!clean`), повтор того же текста.
    pub(crate) fn mark(&mut self, dirty: bool) {
        self.doc.dirty = dirty;
    }

    /// Правки по порядку от текста с номером `revision` до нынешнего; `None` - копия их не
    /// помнит.
    pub(crate) fn since(&self, revision: u64) -> Option<&[Change]> {
        if revision == self.doc.revision {
            return Some(&[]);
        }
        let at = (self.changes.iter()).position(|change| change.from == revision)?;

        Some(&self.changes[at..])
    }
}

/// Все открытые тексты и курсор показанного: повтор после сброса.
#[derive(Debug)]
pub(crate) struct TextsState {
    pub(crate) docs: Arc<[Doc]>,
    pub(crate) caret: Option<Caret>,
}

impl TextsState {
    /// Открыт ли текст `path`.
    pub(crate) fn has(&self, path: &std::path::Path) -> bool {
        self.docs.iter().any(|doc| doc.path == path)
    }
}

impl Message for TextsMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(TextsMsg::Answered(ticket, answer))
    }
}

impl TextsMsg {
    /// Команда `command` тексту `path` номера `revision` (`Apply` с `On::At`).
    pub(crate) fn at(path: PathBuf, revision: u64, command: Command, scroll: ScrollAfter) -> Self {
        let on = On::At { path, revision };

        TextsMsg::Apply {
            on,
            command,
            scroll,
        }
    }
}

/// Место в файле: курсоры (второй край выделения и курсор, главный - последним), верх области
/// местом текста и долей ряда, сдвиг вправо в ширинах символа, свёрнутые строки (первая и
/// последняя скрытая).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placement {
    pub(crate) carets: Vec<(Cursor, Cursor)>,
    pub(crate) top: (Cursor, f64),
    pub(crate) left: f64,
    pub(crate) folds: Vec<(usize, usize)>,
}

/// Курсор показанного текста: путь и номер текста, основной курсор и его выделение, видимые
/// строки показанного и другой панели, причина, текст ли предпросмотра поиска.
#[derive(Clone, Debug)]
pub(crate) struct Caret {
    pub(crate) path: PathBuf,
    pub(crate) revision: u64,
    pub(crate) caret: Cursor,
    pub(crate) selection: Option<(Cursor, Cursor)>,
    pub(crate) visible: Range<usize>,
    pub(crate) other_visible: Option<Range<usize>>,
    pub(crate) cause: CaretCause,
    pub(crate) peek: bool,
}

impl Caret {
    /// То же место, что `other`: всё, кроме причины.
    pub(crate) fn same(&self, other: &Caret) -> bool {
        (&self.path, self.revision, self.caret, self.selection)
            == (&other.path, other.revision, other.caret, other.selection)
            && (&self.visible, &self.other_visible, self.peek)
                == (&other.visible, &other.other_visible, other.peek)
    }
}

/// Отчего сменился курсор: набран текст (`None` - стёрт символ), команда, указатель, прокрутка.
#[derive(Clone, Debug)]
pub(crate) enum CaretCause {
    Typed(Option<Arc<str>>),
    Command,
    Pointer,
    Scroll,
}

impl CaretCause {
    /// Причина курсора после команды `command`: набор, стирание или команда.
    pub(crate) fn of(command: &Command) -> Self {
        match command {
            Command::Type(text) => CaretCause::Typed(Some(text.as_str().into())),
            Command::Delete(_) => CaretCause::Typed(None),
            _ => CaretCause::Command,
        }
    }
}
