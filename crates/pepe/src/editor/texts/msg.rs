//! Сообщения `Texts` и данные его фактов.

use std::path::PathBuf;

use pepe_core::Cursor;

use crate::app::ask::{Message, Ticket};

/// Сообщение открытым текстам.
#[derive(Debug)]
pub(crate) enum TextsMsg {
    /// Закрыть тексты `paths` (вкладки выбрал `Panes`, показанные - последними): без правок -
    /// сразу, с правками - вопрос `Guard`.
    Close { paths: Vec<PathBuf> },
    /// Закрыть открытые из `paths` без вопроса о правках.
    Drop(Vec<PathBuf>),
    /// Закрыть тексты без правок с путём `under` или под ним.
    DropClean { under: PathBuf },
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
