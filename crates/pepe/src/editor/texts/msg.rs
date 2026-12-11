//! Сообщения `Texts` и данные его фактов.

use std::{ops::Range, path::PathBuf, sync::Arc};

use pepe_core::Cursor;

use crate::app::ask::{Message, Ticket};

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
    /// Закрыть тексты без правок с путём `under` или под ним.
    DropClean { under: PathBuf },
}

/// Куда встаёт курсор: начало, конец выделения; `utf16` - позиция в строке от языкового
/// сервера; `center` - строка места встаёт в середину экрана.
#[derive(Clone, Copy, Debug)]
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

impl Message for TextsMsg {
    fn answered(_: Ticket, _: crate::app::Answer) -> Option<Self> {
        None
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
#[expect(
    dead_code,
    reason = "курсор читают History, Hints, Search, Nav, Diag, Vcs (Т3б)"
)]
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

/// Отчего сменился курсор: набран текст (`None` - стёрт символ), команда, указатель, прокрутка.
#[derive(Clone, Debug)]
pub(crate) enum CaretCause {
    #[expect(dead_code, reason = "набор пишет правка (Т3б)")]
    Typed(Option<Arc<str>>),
    Command,
    #[expect(dead_code, reason = "указатель пишет правка (Т3б)")]
    Pointer,
    #[expect(dead_code, reason = "прокрутку пишет правка (Т3б)")]
    Scroll,
}
