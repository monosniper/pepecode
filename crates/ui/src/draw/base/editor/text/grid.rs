//! Сетка нарисованного текста прошлого кадра: место текста под точкой окна без `Editor` -
//! области текста панелей и предпросмотра поиска, их ряды экрана и сдвиги.

use std::collections::HashMap;

use pepe_core::Cursor;

use super::{Row, column_at};
use crate::draw::base::{Area, Painter};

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

    /// Дальше рисуется текст `sheet`; прежний - вернуть после.
    pub(in crate::draw::base) fn drawing(&mut self, sheet: Sheet) -> Sheet {
        std::mem::replace(&mut self.next, sheet)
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

impl Painter {
    /// Нарисованный текст и ближайшая к точке окна `at` граница между символами в нём - по
    /// сетке прошлого кадра; за последним рядом - последняя строка. `None` - точка не над
    /// текстом или её строка не разложена.
    pub fn locate_at(&self, (x, y): (f64, f64)) -> Option<(Sheet, Cursor)> {
        let drawn = self.grid.drawn.iter().rev().find(|drawn| {
            let Area {
                left,
                top,
                width,
                height,
            } = drawn.area;
            (left as f64..(left + width) as f64).contains(&x)
                && (top as f64..(top + height) as f64).contains(&y)
        })?;
        let y = y - drawn.area.top as f64;
        let below = drawn.rows.partition_point(|row| f64::from(row.top) <= y);
        let laid = drawn.rows.get(below.checked_sub(1)?)?;
        let rows = match drawn.sheet {
            Sheet::Own => &self.rows,
            Sheet::Other => &self.grid.other.0,
            Sheet::Peek => &self.grid.peek.0,
        };
        let row: &Row = rows.get(&(laid.line, laid.start))?;
        let x = (x - drawn.area.left as f64) as f32;
        let cell = drawn.cell;
        let x = x.max(drawn.gutter) - drawn.gutter - laid.lead + drawn.shift
            - row.from_cell as f32 * cell;
        let column = column_at(row, x, laid.last, cell);

        Some((
            drawn.sheet,
            Cursor {
                line: laid.line,
                column,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::Command;

    use crate::draw::base::{Painter, Sheet, TextDecorations, tests};

    /// Сетка кадра находит то же место, что поиск по тексту, и в области со сдвигом в окне;
    /// над другой панелью - её место, мимо текста - ничего.
    #[test]
    fn grid_locates_like_the_text_inside_its_area_only() {
        let (width, height) = (600, 200);
        let mut editor = tests::editor("grid.txt", "первая строка\nвторая\nтретья строка текста\n");
        editor.apply(Command::Shift(2.0));
        let mut painter = Painter::new();
        let mut pixels = vec![0; width * height * 2];
        let mut frame = tests::whole(&mut pixels, width);
        let decor = TextDecorations::default();
        painter.begin();
        let mut own = frame.part(0, 40, width, height);
        painter.pane(&mut own, 1.0, (Some(&editor), &decor, None, None), true);
        for x in [0.0, 60.0, 95.0, 400.0] {
            for y in [3.0, 30.0, 50.0, 150.0] {
                let local = painter.locate(x, y, height, 1.0, &editor);
                let window = painter.locate_at((x, y + 40.0));
                assert_eq!(
                    window,
                    local.map(|cursor| (Sheet::Own, cursor)),
                    "точка {x}, {y}"
                );
            }
        }
        assert_eq!(painter.locate_at((10.0, 20.0)), None);
        let mut other = frame.part(0, 40 + height, width, height);
        painter.other_pane(&mut other, 1.0, (Some(&editor), &decor, None, None));
        let (sheet, _) = painter.locate_at((60.0, 50.0 + height as f64)).unwrap();
        assert_eq!(sheet, Sheet::Other);
    }
}
