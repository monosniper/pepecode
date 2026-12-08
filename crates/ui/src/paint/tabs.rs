//! Вкладки: ряды, место броска вкладки, сдвиг соседей при протяжке (`spread`), призрак
//! вкладки.

use std::{collections::HashSet, path::PathBuf};

use pepe_core::Editor;

use super::{Area, Canvas, Face, Painter, Rect, Target, hits::Role, layout::SPACE, tree::GAP};
use super::{Icon, Size, float::Lift};

/// Отступ над верхним рядом вкладок.
const TABS_TOP: f32 = 6.0;

/// Наибольшее число рядов вкладок на экране.
pub const TAB_ROWS: usize = 3;
/// Вкладка при масштабе 1: высота (стоит на нижней кромке ряда высотой `size-head`), отступы
/// слева и справа, место знака закрытия.
const TAB: f32 = 30.0;
const TAB_LEFT: f32 = 12.0;
const TAB_RIGHT: f32 = 4.0;
const CLOSE: f32 = 18.0;

/// Высота рядов вкладок: над верхним рядом отступ, ряды стоят вплотную.
pub(super) fn tabs_height(scale: f32, rows: usize) -> usize {
    super::size(TABS_TOP, scale) + rows * super::size(TAB, scale)
}

/// Ряд, левый и правый край каждой вкладки шириной из `sizes` в полосе шириной `width`
/// пикселей с промежутком `gap` между вкладками: вкладка, не поместившаяся в ряд, начинает
/// следующий. Ряд вкладки `active` - нижний: он срастается с листом редактора.
fn places(sizes: Vec<f32>, width: f32, gap: f32, active: usize) -> Vec<(usize, f32, f32)> {
    let (mut row, mut left) = (0, 0.0);
    let mut placed: Vec<_> = (sizes.into_iter())
        .map(|size| {
            if left > 0.0 && left + size > width {
                (row, left) = (row + 1, 0.0);
            }
            left += size + gap;

            (row, left - size - gap, left - gap)
        })
        .collect();
    if let Some(&(shown, ..)) = placed.get(active) {
        for (at, ..) in &mut placed {
            *at = match (*at).cmp(&shown) {
                std::cmp::Ordering::Less => *at,
                std::cmp::Ordering::Equal => row,
                std::cmp::Ordering::Greater => *at - 1,
            };
        }
    }

    placed
}

/// Верх видимого ряда `row` от верха полосы вкладок.
pub fn tab_row_top(row: usize, scale: f32) -> usize {
    tabs_height(scale, row)
}

/// Сдвиг вкладок ряда по горизонтали во время протяжки: вкладки за протянутой `dragged` в её
/// ряду смыкаются на `room`, перед вкладкой `gap.0` в ряду `gap.1` открывается место `room`.
/// `placed` - места из `tab_places`.
pub fn spread(
    placed: &[(usize, f32, f32)],
    dragged: Option<usize>,
    gap: Option<(usize, usize)>,
    room: f32,
) -> Vec<f32> {
    let from = dragged.and_then(|index| Some((index, placed.get(index)?.0)));
    (placed.iter().enumerate())
        .map(|(index, &(row, ..))| {
            if Some(index) == dragged {
                return 0.0;
            }
            let closed = from.is_some_and(|(at, from)| row == from && index > at);
            let opened = gap.is_some_and(|(slot, at)| row == at && index >= slot);
            match (closed, opened) {
                (true, false) => -room,
                (false, true) => room,
                _ => 0.0,
            }
        })
        .collect()
}

impl Painter {
    /// Ширины вкладок: имя файла с отступами и местом знака закрытия.
    pub(super) fn tab_sizes(&mut self, scale: f32, tabs: &[Editor]) -> Vec<f32> {
        let around = (TAB_LEFT + GAP + CLOSE + TAB_RIGHT) * scale;

        (tabs.iter())
            .map(|editor| self.measure(Face::Body, name(editor), scale) + around)
            .collect()
    }

    /// Места вкладок в полосе шириной `width` пикселей, от её левого края: ряд, левый и правый
    /// край.
    pub fn tab_places(
        &mut self,
        scale: f32,
        tabs: &[Editor],
        width: usize,
        active: usize,
    ) -> Vec<(usize, f32, f32)> {
        let pad = SPACE * scale;
        let sizes = self.tab_sizes(scale, tabs);
        let mut placed = places(sizes, width as f32 - 2.0 * pad, scale, active);
        for (_, left, right) in &mut placed {
            (*left, *right) = (*left + pad, *right + pad);
        }

        placed
    }

    /// Число рядов, которые вкладки занимают в полосе шириной `width` пикселей, не меньше одного;
    /// ряд показанной вкладки - последний.
    pub fn tab_rows(&mut self, scale: f32, tabs: &[Editor], width: usize) -> usize {
        (self.tab_places(scale, tabs, width, 0).iter())
            .map(|&(row, ..)| row + 1)
            .max()
            .unwrap_or(1)
    }

    /// Место броска вкладки в точке (`x`, `y`) полосы шириной `width`, верхний видимый ряд
    /// которой - `top`, при показанной вкладке `active`; `dragged` - протягиваемая вкладка этой
    /// полосы, её место в ряду считается сомкнутым. Номер вкладки, перед которой встанет
    /// брошенная (число вкладок - в конец), и ряд места.
    #[allow(clippy::too_many_arguments)]
    pub fn tab_slot(
        &mut self,
        (x, y): (f64, f64),
        scale: f32,
        tabs: &[Editor],
        (width, top): (usize, usize),
        active: usize,
        dragged: Option<usize>,
    ) -> (usize, usize) {
        let below = (y - f64::from(TABS_TOP * scale)).max(0.0);
        let (x, row) = (x as f32, top + below as usize / super::size(TAB, scale));
        let mut placed = self.tab_places(scale, tabs, width, active);
        if let Some(&(from, left, right)) = dragged.and_then(|index| placed.get(index)) {
            let room = right - left + scale;
            let index = dragged.unwrap_or_default();
            for (at, place) in placed.iter_mut().enumerate() {
                if place.0 == from && at > index {
                    (place.1, place.2) = (place.1 - room, place.2 - room);
                }
            }
        }
        let in_row: Vec<_> = (placed.iter().enumerate())
            .filter(|(index, (at, ..))| *at == row && Some(*index) != dragged)
            .collect();
        let before = in_row
            .iter()
            .find(|(_, (_, left, right))| x < (left + right) / 2.0);
        match (before, in_row.last(), placed.last()) {
            (Some(&(index, &(at, ..))), ..) => (index, at),
            (None, Some(&(index, &(at, ..))), _) => (index + 1, at),
            (None, None, Some(&(at, ..))) => (tabs.len(), at),
            (None, None, None) => (0, row),
        }
    }

    /// Протягиваемая вкладка `editor` под указателем: та же вкладка над всем окном, с тенью,
    /// левый верх - `at`.
    pub fn tab_ghost(&mut self, canvas: &mut Canvas, scale: f32, editor: &Editor, at: (f32, f32)) {
        let theme = self.theme;
        let width = self.tab_sizes(scale, std::slice::from_ref(editor))[0];
        let tab = super::size(TAB, scale);
        let place = Rect {
            left: at.0,
            top: at.1.round() as i32,
            width,
            height: tab,
        };
        self.shadow(canvas, scale, place, Lift::Low);
        let span = (place.left, place.right());
        let radius = Lift::Low.radius() * scale;
        canvas.round(span, place.top, tab, radius, theme.background);
        let line = (place.left, place.right(), place.top);
        self.tab_label(
            canvas,
            scale,
            editor,
            line,
            theme.text,
            (false, true, false),
        );
    }

    /// Имя вкладки `editor` в месте (`left`, `right`, `top`) цветом `color` с точкой
    /// несохранённого или знаком закрытия: `hovered` - под указателем, `shown` - показанная,
    /// `closing` - указатель на знаке закрытия.
    fn tab_label(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        editor: &Editor,
        (left, right, tab_top): (f32, f32, i32),
        color: u32,
        (hovered, shown, closing): (bool, bool, bool),
    ) {
        let theme = self.theme;
        let tab = super::size(TAB, scale);
        let close = right - (CLOSE + TAB_RIGHT) * scale;
        if closing {
            let side = super::size(CLOSE, scale);
            let top = tab_top + (tab as i32 - side as i32) / 2;
            canvas.round(
                (close, close + CLOSE * scale),
                top,
                side,
                4.0 * scale,
                theme.active,
            );
        }
        let mark = (
            close + CLOSE * scale / 2.0,
            tab_top as f32 + tab as f32 / 2.0,
        );
        match (editor.is_dirty() && !hovered, shown || hovered) {
            (true, _) => {
                let side = super::size(5.0, scale);
                let half = side as f32 / 2.0;
                let top = (mark.1 - half).round() as i32;
                let dot = (mark.0 - half, mark.0 + half);
                canvas.round(dot, top, side, half, theme.muted);
            }
            (false, true) => {
                let color = if closing { theme.text } else { theme.dim };
                let half = Size::S12.width(scale) / 2.0;
                let at = (mark.0 - half, (mark.1 - half).round() as i32);
                self.icons
                    .draw(canvas, scale, Icon::X, Size::S12, at, color);
            }
            (false, false) => {}
        }
        let text_left = left + TAB_LEFT * scale;
        let text_top = Face::Body.centered(tab_top, tab, scale);
        let named = self.write(
            canvas,
            scale,
            Face::Body,
            &*name(editor),
            (text_left, text_top),
            color,
        );
        // Имя файла с замечаниями подчёркнуто волной.
        if let Some(color) = self.wave_color(editor.buffer().path(), false) {
            let bottom = text_top + Face::Body.line(scale) as i32;
            super::wave(canvas, text_left, text_left + named, bottom, scale, color);
        }
    }

    /// Подсвечивает место редактора, бросок вкладки на которое откроет её в новой панели.
    pub fn drop_zone(&mut self, canvas: &mut Canvas) {
        canvas.scrim((self.theme.accent, super::FILL_SELECTED), None);
    }

    /// Рисует ряды вкладок начиная с ряда `top`: имена открытых файлов, вкладка `active` - на
    /// цвете листа и срастается с ним, черта над ней яркая, пока клавиши у редактора (`focused`).
    /// Вкладки - часть общего ряда с номера `first`: по нему подсветка под указателем.
    /// У файла с несохранёнными правками на месте знака закрытия точка; имена из `marked`
    /// написаны цветом изменённого. Вкладка сдвинута на свой `shifts`, вкладка `hidden`
    /// (протягиваемая) не рисуется.
    /// В карте попаданий: вкладки - `Target::Tab` (роли `Tab` и `Button`).
    #[allow(clippy::too_many_arguments)]
    pub fn tabs(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        tabs: &[Editor],
        (active, top, first): (usize, usize, usize),
        focused: bool,
        marked: &HashSet<PathBuf>,
        (shifts, hidden): (&[f32], Option<usize>),
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let (tab, above) = (super::size(TAB, scale), super::size(TABS_TOP, scale));
        let shown = self.tab_places(scale, tabs, width, active);
        let mut sheet = None;
        for (index, (editor, &(row, left, right))) in tabs.iter().zip(&shown).enumerate() {
            let Some(row) = row.checked_sub(top).filter(|&row| row < TAB_ROWS) else {
                continue;
            };
            if Some(index) == hidden {
                continue;
            }
            let shift = shifts.get(index).copied().unwrap_or(0.0);
            let (left, right) = (left + shift, right + shift);
            let tab_top = (above + row * tab) as i32;
            let close = right - (CLOSE + TAB_RIGHT) * scale;
            let place = Rect {
                left,
                top: tab_top,
                width: right - left,
                height: tab,
            };
            self.hit(canvas, place, Target::Tab(first + index, false), Role::Tab);
            let cross = Rect {
                left: close,
                width: right - close,
                ..place
            };
            self.hit(
                canvas,
                cross,
                Target::Tab(first + index, true),
                Role::Button,
            );
            let hovered = matches!(self.hover, Target::Tab(tab, _) if tab == first + index);
            let color = if index == active {
                // Скругление сверху: низ уходит за край полосы.
                let radius = 10.0 * scale;
                let reach = tab + radius as usize;
                canvas.round((left, right), tab_top, reach, radius, theme.background);
                sheet = Some((left, right, tab_top));

                theme.text
            } else if hovered {
                let radius = 6.0 * scale;
                let reach = tab + radius as usize;
                let lit = super::on_frame(&theme, super::FILL_HOVER);
                canvas.round((left, right), tab_top, reach, radius, lit);

                theme.text
            } else {
                theme.muted
            };
            let color = match marked.contains(editor.buffer().path()) {
                true => theme.modified,
                false => color,
            };
            // Знак закрытия виден у показанной вкладки и под указателем; под самим указателем
            // он на подложке и ярче.
            let closing = self.hover == Target::Tab(first + index, true);
            let line = (left, right, tab_top);
            let state = (hovered, index == active, closing);
            self.tab_label(canvas, scale, editor, line, color, state);
        }
        // Показанная вкладка срастается с листом вогнутыми углами снизу, над ней - черта.
        if let Some((left, right, tab_top)) = sheet {
            let radius = 6.0 * scale;
            let bottom = height as f32 - radius;
            canvas.fillet(
                (left - radius, bottom),
                radius,
                (1.0, 1.0),
                theme.background,
            );
            canvas.fillet(
                (right + radius, bottom),
                radius,
                (-1.0, 1.0),
                theme.background,
            );
            let line = if focused { theme.accent } else { theme.dim };
            let inset = 8.0 * scale;
            let thick = super::size(2.0, scale);
            canvas.fill(left + inset, right - inset, tab_top, thick, line);
        }
    }
}

fn name(editor: &Editor) -> std::borrow::Cow<'_, str> {
    editor
        .buffer()
        .path()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
}

#[cfg(test)]
mod tests {
    use super::{super::tests::editor, *};

    #[test]
    fn dropped_tab_slot_is_before_the_tab_whose_middle_is_right_of_the_pointer() {
        let mut painter = Painter::new();
        let tabs = [editor("a", ""), editor("b", ""), editor("c", "")];
        let places = painter.tab_places(1.0, &tabs, 5000, 0);
        let (left, right) = (places[1].1, places[1].2);
        let slot = |painter: &mut Painter, x: f32, dragged| {
            painter.tab_slot((f64::from(x), 10.0), 1.0, &tabs, (5000, 0), 0, dragged)
        };
        assert_eq!(slot(&mut painter, 0.0, None), (0, 0));
        assert_eq!(slot(&mut painter, left + 1.0, None).0, 1);
        assert_eq!(slot(&mut painter, right - 1.0, None), (2, 0));
        assert_eq!(slot(&mut painter, 4000.0, None).0, 3);
        // Ниже рядов - в конец.
        let below = painter.tab_slot((10.0, 200.0), 1.0, &tabs, (5000, 0), 0, None);
        assert_eq!(below, (3, 0));
        // Место протягиваемой первой вкладки сомкнуто: середина "c" сдвигается влево на её ширину.
        let room = places[0].2 - places[0].1 + 1.0;
        let c_middle = (places[2].1 + places[2].2) / 2.0 - room;
        assert_eq!(slot(&mut painter, c_middle - 1.0, Some(0)).0, 2);
        assert_eq!(slot(&mut painter, c_middle + 1.0, Some(0)).0, 3);
    }

    #[test]
    fn neighbours_close_behind_the_dragged_tab_and_open_before_the_slot() {
        // Два ряда: 0-2 и 3-4.
        let placed = [
            (0, 0.0, 50.0),
            (0, 51.0, 101.0),
            (0, 102.0, 152.0),
            (1, 0.0, 50.0),
            (1, 51.0, 101.0),
        ];
        let room = 51.0;
        // Без протяжки и броска - на местах.
        assert_eq!(spread(&placed, None, None, room), vec![0.0; 5]);
        // Протянута 0-я, место - перед 2-й в том же ряду: 1-я смыкается, 2-я остаётся.
        assert_eq!(
            spread(&placed, Some(0), Some((2, 0)), room),
            vec![0.0, -room, 0.0, 0.0, 0.0]
        );
        // Место там же, где была вкладка: никто не двигается.
        assert_eq!(spread(&placed, Some(1), Some((1, 0)), room), vec![0.0; 5]);
        assert_eq!(spread(&placed, Some(1), Some((2, 0)), room), vec![0.0; 5]);
        // В другой ряд: свой ряд смыкается, в чужом раздвигаются вкладки с места броска.
        assert_eq!(
            spread(&placed, Some(1), Some((4, 1)), room),
            vec![0.0, 0.0, -room, 0.0, room]
        );
        // Вкладка из другой панели: здесь только раздвижка; место в конце ряда - никого.
        assert_eq!(
            spread(&placed, None, Some((0, 0)), room),
            vec![room, room, room, 0.0, 0.0]
        );
        assert_eq!(spread(&placed, None, Some((5, 1)), room), vec![0.0; 5]);
    }

    #[test]
    fn tab_is_found_by_the_width_of_its_name() {
        let mut painter = Painter::new();
        let tabs = [editor("ab.rs", ""), editor("c", "")];
        // Имена файлов теста начинаются с общего префикса: ширина считается по полному имени.
        let name = tabs[0]
            .buffer()
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy();
        let first =
            f64::from(painter.measure(Face::Body, name, 1.0) + TAB_LEFT + GAP + CLOSE + TAB_RIGHT);
        let mut pixels = vec![0; 5000 * 80];
        let mut at = |painter: &mut Painter, (x, y): (f64, f64), (width, top, active)| {
            let area = Area {
                left: 0,
                top: 0,
                width,
                height: 80,
            };
            painter.begin();
            let mut canvas = Canvas::new(&mut pixels, 5000, area);
            let places = (active, top, 0);
            painter.tabs(
                &mut canvas,
                1.0,
                &tabs,
                places,
                true,
                &HashSet::new(),
                (&[], None),
            );
            match painter.hits().at((x, y)).map(|hit| hit.target) {
                Some(Target::Tab(index, close)) => Some((index, close)),
                _ => None,
            }
        };
        let wide = (5000, 0, 0);

        // Вкладки начинаются в 6 от края полосы, между ними пиксель.
        assert_eq!(at(&mut painter, (7.0, 10.0), wide), Some((0, false)));
        assert_eq!(
            at(&mut painter, (6.0 + first - 23.0, 10.0), wide),
            Some((0, false))
        );
        assert_eq!(
            at(&mut painter, (6.0 + first - 21.0, 10.0), wide),
            Some((0, true))
        );
        assert_eq!(
            at(&mut painter, (6.0 + first + 2.0, 10.0), wide),
            Some((1, false))
        );
        assert_eq!(at(&mut painter, (1.0, 10.0), wide), None);
        assert_eq!(at(&mut painter, (4999.0, 10.0), wide), None);

        // Полоса, в которую помещается одна вкладка: вторая уходит в другой ряд, а ряд
        // показанной вкладки - нижний.
        let narrow = first as usize + 13;
        assert_eq!(painter.tab_rows(1.0, &tabs, narrow), 2);
        assert_eq!(painter.tab_rows(1.0, &tabs, 5000), 1);
        assert_eq!(painter.tab_rows(1.0, &[], 5000), 1);
        assert_eq!(
            at(&mut painter, (7.0, 40.0), (narrow, 0, 0)),
            Some((0, false))
        );
        assert_eq!(
            at(&mut painter, (7.0, 10.0), (narrow, 0, 0)),
            Some((1, false))
        );
        assert_eq!(
            at(&mut painter, (7.0, 10.0), (narrow, 0, 1)),
            Some((0, false))
        );
        assert_eq!(
            at(&mut painter, (7.0, 10.0), (narrow, 1, 0)),
            Some((0, false))
        );
        // Вкладка шире полосы занимает свой ряд одна.
        assert_eq!(painter.tab_rows(1.0, &tabs, 1), 2);
    }
}
