//! Сетка нарисованного текста прошлого кадра: место текста под точкой окна без `Editor` -
//! области текста панелей и предпросмотра поиска, их ряды экрана и сдвиги.

use std::collections::HashMap;

use super::Row;
use crate::draw::base::Area;

/// Нарисованный текст: панель (`true` - другая, без клавиш) или предпросмотр поиска по проекту.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sheet {
    #[default]
    Own,
    Other,
    Peek,
}

/// Ряд экрана: верх от верха области, строка файла, первый символ окна строки (ключ разложенного),
/// отступ продолжения, последний ли это ряд строки.
pub(in crate::draw::base) struct Laid {
    pub(in crate::draw::base) top: i32,
    pub(in crate::draw::base) line: usize,
    pub(in crate::draw::base) start: usize,
    pub(in crate::draw::base) lead: f32,
    pub(in crate::draw::base) last: bool,
}

/// Область текста кадра в пикселях окна, ширина колонки номеров, сдвиг текста влево, ширина
/// символа и ряды.
struct Drawn {
    sheet: Sheet,
    area: Area,
    gutter: f32,
    shift: f32,
    cell: f32,
    rows: Vec<Laid>,
}

/// Разложенные строки области и их ключ.
type Rows = (HashMap<(usize, usize), Row>, crate::draw::base::LayoutKey);

/// Нарисованные области текста кадра, та, что рисуется сейчас, и разложенные строки
/// предпросмотра поиска и другой панели (у панели с клавишами - `Painter::rows`).
#[derive(Default)]
pub(in crate::draw::base) struct Grid {
    drawn: Vec<Drawn>,
    next: Sheet,
    pub(in crate::draw::base) peek: Rows,
    pub(in crate::draw::base) other: Rows,
}

impl Grid {
    /// Новый кадр.
    pub(in crate::draw::base) fn clear(&mut self) {
        self.drawn.clear();
    }

    /// Текст нарисован в области `area`: колонка номеров `gutter`, сдвиг `shift`, символ `cell`.
    pub(in crate::draw::base) fn laid(
        &mut self,
        area: Area,
        (gutter, shift, cell): (f32, f32, f32),
        rows: Vec<Laid>,
    ) {
        let sheet = self.next;
        self.drawn.retain(|drawn| drawn.sheet != sheet);
        self.drawn.push(Drawn {
            sheet,
            area,
            gutter,
            shift,
            cell,
            rows,
        });
    }
}
