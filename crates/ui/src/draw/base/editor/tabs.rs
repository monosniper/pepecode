//! Вкладки: ряды, место броска вкладки, раскладка соседей при протяжке (`tab_spread`),
//! призрак вкладки.

use pepe_core::Editor;

use crate::draw::base::{
    Face, Painter, Rect,
    editor::layout::SPACE,
    files::tree::GAP,
    kit::{Area, Canvas, Elevation, Icon, Role, Size, Target, Tip},
};

/// Отступ над верхним рядом вкладок.
const TABS_TOP: f32 = 6.0;

/// Наибольшее число рядов вкладок на экране.
pub const TAB_ROWS: usize = 3;
/// Вкладка при масштабе 1: высота (стоит на нижней кромке ряда высотой `size-head`), отступы
/// слева и справа, место знака закрытия; между значком типа, именем и знаком закрытия - `GAP`.
pub(crate) const TAB: f32 = 30.0;
pub(crate) const TAB_LEFT: f32 = 12.0;
pub(crate) const TAB_RIGHT: f32 = 4.0;
pub(crate) const CLOSE: f32 = 18.0;

/// Высота рядов вкладок: над верхним рядом отступ, ряды стоят вплотную.
pub(in crate::draw::base) fn tabs_height(scale: f32, rows: usize) -> usize {
    crate::draw::base::size(TABS_TOP, scale) + rows * crate::draw::base::size(TAB, scale)
}

/// Ряд, левый и правый край каждого места шириной из `sizes` в полосе шириной `width`
/// пикселей с промежутком `gap` между местами: место, не поместившееся в ряд, начинает
/// следующий.
fn wrap(sizes: &[f32], width: f32, gap: f32) -> Vec<(usize, f32, f32)> {
    let (mut row, mut left) = (0, 0.0);

    (sizes.iter())
        .map(|&size| {
            if left > 0.0 && left + size > width {
                (row, left) = (row + 1, 0.0);
            }
            left += size + gap;

            (row, left - size - gap, left - gap)
        })
        .collect()
}

/// Верх видимого ряда `row` от верха полосы вкладок.
pub fn tab_row_top(row: usize, scale: f32) -> usize {
    tabs_height(scale, row)
}

/// Ширина вкладки с именем файла шириной `name` (`Painter::text_width`): отступы, значок типа,
/// место знака закрытия.
pub fn tab_width(name: f32, scale: f32) -> f32 {
    name + (TAB_LEFT + 2.0 * GAP + CLOSE + TAB_RIGHT) * scale + Size::S16.width(scale)
}

/// Места вкладок шириной `sizes` (`tab_width`) в полосе шириной `width` пикселей, от её левого
/// края: ряд, левый и правый край. Вкладки заполняют ряды по порядку, ряды не переставляются.
pub fn tab_places(scale: f32, sizes: &[f32], width: usize) -> Vec<(usize, f32, f32)> {
    let all = laid(scale, sizes, width, (None, None));

    all.into_iter().flatten().collect()
}

/// Места вкладок, как у `tab_places`, когда протянутая вкладка `dragged` вынута (её места
/// нет), а перед вкладкой `gap.0` (число вкладок - в конце) открыто место шириной `gap.1`.
fn laid(
    scale: f32,
    sizes: &[f32],
    width: usize,
    (dragged, gap): (Option<usize>, Option<(usize, f32)>),
) -> Vec<Option<(usize, f32, f32)>> {
    let pad = SPACE * scale;
    // Номер вкладки каждого места; `None` - открытое место.
    let mut order: Vec<_> = (0..sizes.len())
        .filter(|&index| Some(index) != dragged)
        .map(Some)
        .collect();
    if let Some((slot, _)) = gap {
        let at = (order.iter())
            .position(|index| index.is_some_and(|index| index >= slot))
            .unwrap_or(order.len());
        order.insert(at, None);
    }
    let widths: Vec<_> = (order.iter())
        .map(|index| index.map_or_else(|| gap.map_or(0.0, |gap| gap.1), |index| sizes[index]))
        .collect();
    let moved = wrap(&widths, width as f32 - 2.0 * pad, scale);
    let mut placed = vec![None; sizes.len()];
    for (index, (at, left, right)) in order.into_iter().zip(moved) {
        if let Some(index) = index {
            placed[index] = Some((at, left + pad, right + pad));
        }
    }

    placed
}

/// Сдвиг каждой вкладки по горизонтали и вертикали во время протяжки: от места из
/// `tab_places` к месту в рядах, где протянутая вкладка этой полосы `dragged` вынута, а перед
/// вкладкой `gap.0` (число вкладок - в конце) открыто место шириной `gap.1`. Вкладки, не
/// влезающие в ряд, переносятся на следующий.
pub fn tab_spread(
    scale: f32,
    sizes: &[f32],
    width: usize,
    dragged: Option<usize>,
    gap: Option<(usize, f32)>,
) -> Vec<(f32, f32)> {
    let shown = tab_places(scale, sizes, width);
    let moved = laid(scale, sizes, width, (dragged, gap));
    let tab = crate::draw::base::size(TAB, scale) as f32;

    (shown.iter().zip(moved))
        .map(|(&(row, left, _), to)| {
            to.map_or((0.0, 0.0), |(to, at, _)| {
                (at - left, (to as f32 - row as f32) * tab)
            })
        })
        .collect()
}

/// Место броска вкладки в точке (`x`, `y`) полосы шириной `width`, верхний видимый ряд
/// которой - `top`: номер вкладки, перед которой встанет брошенная (число вкладок - в
/// конец). `dragged` - протягиваемая вкладка этой полосы: места считаются по рядам без неё,
/// как в `tab_spread`.
pub fn tab_slot(
    (x, y): (f64, f64),
    scale: f32,
    sizes: &[f32],
    (width, top): (usize, usize),
    dragged: Option<usize>,
) -> usize {
    let below = (y - f64::from(TABS_TOP * scale)).max(0.0);
    let (x, row) = (
        x as f32,
        top + below as usize / crate::draw::base::size(TAB, scale),
    );
    let placed = laid(scale, sizes, width, (dragged, None));
    let in_row: Vec<_> = (placed.iter().enumerate())
        .filter_map(|(index, place)| Some((index, place.filter(|place| place.0 == row)?)))
        .collect();
    let before = (in_row.iter()).find(|(_, (_, left, right))| x < (left + right) / 2.0);
    match (before, in_row.last()) {
        (Some(&(index, _)), _) => index,
        (None, Some(&(index, _))) => index + 1,
        (None, None) => sizes.len(),
    }
}

impl Painter {
    /// Ширины вкладок: имя файла с отступами и местом знака закрытия.
    pub(in crate::draw::base) fn tab_sizes(&mut self, scale: f32, tabs: &[&Editor]) -> Vec<f32> {
        (tabs.iter())
            .map(|editor| tab_width(self.measure(Face::Body, name(editor), scale), scale))
            .collect()
    }

    /// Места вкладок `tabs`, как у `tab_places`.
    pub(crate) fn tab_places(
        &mut self,
        scale: f32,
        tabs: &[&Editor],
        width: usize,
    ) -> Vec<(usize, f32, f32)> {
        tab_places(scale, &self.tab_sizes(scale, tabs), width)
    }

    /// Протягиваемая вкладка `editor` под указателем: та же вкладка над всем окном, с тенью,
    /// левый верх - `at`.
    pub fn tab_ghost(&mut self, canvas: &mut Canvas, scale: f32, editor: &Editor, at: (f32, f32)) {
        let theme = self.theme;
        let width = self.tab_sizes(scale, &[editor])[0];
        let tab = crate::draw::base::size(TAB, scale);
        let place = Rect {
            left: at.0,
            top: at.1.round() as i32,
            width,
            height: tab,
        };
        self.shadow(canvas, scale, place, Elevation::Low);
        let span = (place.left, place.right());
        let radius = Elevation::Low.radius() * scale;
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
        let tab = crate::draw::base::size(TAB, scale);
        let close = right - (CLOSE + TAB_RIGHT) * scale;
        if closing {
            let side = crate::draw::base::size(CLOSE, scale);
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
                let side = crate::draw::base::size(5.0, scale);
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
        // Имя файла начинается со значка его типа.
        let path = editor.buffer().path();
        let file = path.file_name().map(|name| name.to_string_lossy());
        let (sign, tint) = self.file_sign(file.as_deref().unwrap_or_default(), theme.dim);
        let sign_left = left + TAB_LEFT * scale;
        let sign_top = Size::S16.top(tab_top, tab, scale);
        (self.icons).draw(canvas, scale, sign, Size::S16, (sign_left, sign_top), tint);
        let text_left = sign_left + Size::S16.width(scale) + GAP * scale;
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
        if let Some(color) = self.squiggle_color(editor.buffer().path(), false) {
            let bottom = text_top + Face::Body.line(scale) as i32;
            crate::draw::base::squiggle(canvas, text_left, text_left + named, bottom, scale, color);
        }
    }

    /// Подсвечивает место редактора, бросок вкладки на которое откроет её в новой панели.
    pub fn drop_zone(&mut self, canvas: &mut Canvas) {
        canvas.scrim((self.theme.accent, crate::draw::base::FILL_SELECTED), None);
    }

    /// Рисует ряды вкладок начиная с ряда `top`: имена открытых файлов, вкладка `active` - на
    /// цвете листа с чертой над ней, яркой, пока клавиши у редактора (`focused`); в нижнем
    /// видимом ряду она срастается с листом.
    /// Вкладки - часть общего ряда с номера `first`: по нему подсветка под указателем.
    /// У файла с несохранёнными правками на месте знака закрытия точка; цвет имени - по пути
    /// (`name_color`). Вкладка сдвинута на свой `shifts` по горизонтали и вертикали, вкладка `hidden`
    /// (протягиваемая) не рисуется.
    /// В карте попаданий: вкладки - `Target::Tab` (роли `Tab` и `Button`), у вкладки под
    /// указателем подсказка `tip`.
    #[allow(clippy::too_many_arguments)]
    pub fn tabs(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        tabs: &[&Editor],
        (active, top, first): (usize, usize, usize),
        focused: bool,
        (shifts, hidden): (&[(f32, f32)], Option<usize>),
        tip: Option<&str>,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let (tab, above) = (
            crate::draw::base::size(TAB, scale),
            crate::draw::base::size(TABS_TOP, scale),
        );
        let shown = self.tab_places(scale, tabs, width);
        let mut sheet = None;
        for (index, (editor, &(row, left, right))) in tabs.iter().zip(&shown).enumerate() {
            let shift = shifts.get(index).copied().unwrap_or_default();
            let (left, right) = (left + shift.0, right + shift.0);
            let row = row as i32 - top as i32;
            let tab_top = (above as i32 + row * tab as i32) + shift.1.round() as i32;
            let outside = tab_top + tab as i32 <= above as i32 || tab_top >= height as i32;
            if outside || Some(index) == hidden {
                continue;
            }
            let close = right - (CLOSE + TAB_RIGHT) * scale;
            let place = Rect {
                left,
                top: tab_top,
                width: right - left,
                height: tab,
            };
            let target = Target::Tab(first + index, false);
            self.hit(canvas, place, target, Role::Tab);
            if let Some(tip) = tip.filter(|_| self.hover == target) {
                self.tip(target, Tip::Text(tip.into()));
            }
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
            // Нижний видимый ряд: скругление только сверху, низ уходит за край полосы.
            let low = tab_top + tab as i32 >= height as i32;
            let color = if index == active {
                let radius = if low { 10.0 } else { 6.0 } * scale;
                let reach = if low { tab + radius as usize } else { tab };
                canvas.round((left, right), tab_top, reach, radius, theme.background);
                sheet = Some((left, right, tab_top, low));

                theme.text
            } else if hovered {
                let radius = 6.0 * scale;
                let reach = if low { tab + radius as usize } else { tab };
                let lit = crate::draw::base::on_frame(&theme, crate::draw::base::FILL_HOVER);
                canvas.round((left, right), tab_top, reach, radius, lit);

                theme.text
            } else {
                theme.muted
            };
            let color = self.name_color(editor.buffer().path(), false, color);
            // Знак закрытия виден у показанной вкладки и под указателем; под самим указателем
            // он на подложке и ярче.
            let closing = self.hover == Target::Tab(first + index, true);
            let line = (left, right, tab_top);
            let state = (hovered, index == active, closing);
            self.tab_label(canvas, scale, editor, line, color, state);
        }
        // Показанная вкладка нижнего ряда срастается с листом вогнутыми углами снизу; над
        // показанной на любом ряду - черта.
        if let Some((left, right, tab_top, low)) = sheet {
            if low {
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
            }
            let line = if focused { theme.accent } else { theme.dim };
            let inset = 8.0 * scale;
            let thick = crate::draw::base::size(2.0, scale);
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
    use super::*;
    use crate::draw::base::tests::editor;

    impl Painter {
        fn tab_spread(
            &mut self,
            scale: f32,
            tabs: &[&Editor],
            width: usize,
            dragged: Option<usize>,
            gap: Option<(usize, f32)>,
        ) -> Vec<(f32, f32)> {
            tab_spread(scale, &self.tab_sizes(scale, tabs), width, dragged, gap)
        }

        fn tab_slot(
            &mut self,
            at: (f64, f64),
            scale: f32,
            tabs: &[&Editor],
            strip: (usize, usize),
            dragged: Option<usize>,
        ) -> usize {
            tab_slot(at, scale, &self.tab_sizes(scale, tabs), strip, dragged)
        }
    }

    fn rows(placed: &[(usize, f32, f32)]) -> usize {
        (placed.iter()).map(|&(row, ..)| row + 1).max().unwrap_or(1)
    }

    #[test]
    fn dropped_tab_slot_is_before_the_tab_whose_middle_is_right_of_the_pointer() {
        let mut painter = Painter::new();
        let tabs = [editor("a", ""), editor("b", ""), editor("c", "")];
        let tabs: Vec<&Editor> = tabs.iter().collect();
        let places = painter.tab_places(1.0, &tabs, 5000);
        let (left, right) = (places[1].1, places[1].2);
        let slot = |painter: &mut Painter, x: f32, dragged| {
            painter.tab_slot((f64::from(x), 10.0), 1.0, &tabs, (5000, 0), dragged)
        };
        assert_eq!(slot(&mut painter, 0.0, None), 0);
        assert_eq!(slot(&mut painter, left + 1.0, None), 1);
        assert_eq!(slot(&mut painter, right - 1.0, None), 2);
        assert_eq!(slot(&mut painter, 4000.0, None), 3);
        // Ниже рядов - в конец.
        let below = painter.tab_slot((10.0, 200.0), 1.0, &tabs, (5000, 0), None);
        assert_eq!(below, 3);
        // Место протягиваемой первой вкладки сомкнуто: середина "c" сдвигается влево на её ширину.
        let room = places[0].2 - places[0].1 + 1.0;
        let c_middle = (places[2].1 + places[2].2) / 2.0 - room;
        assert_eq!(slot(&mut painter, c_middle - 1.0, Some(0)), 2);
        assert_eq!(slot(&mut painter, c_middle + 1.0, Some(0)), 3);
    }

    /// Сдвиг совпадает с ожидаемым до ошибки округления дробных ширин.
    fn near(moved: (f32, f32), expected: (f32, f32)) {
        let off = (moved.0 - expected.0)
            .abs()
            .max((moved.1 - expected.1).abs());
        assert!(off < 1e-3, "{moved:?} {expected:?}");
    }

    #[test]
    fn dragged_neighbours_wrap_to_the_next_row_like_the_rows_of_tabs() {
        let mut painter = Painter::new();
        let tabs = [
            editor("a", ""),
            editor("b", ""),
            editor("c", ""),
            editor("d", ""),
        ];
        let tabs: Vec<&Editor> = tabs.iter().collect();
        let wide = painter.tab_places(1.0, &tabs, 5000);
        let size: Vec<f32> = wide.iter().map(|&(_, left, right)| right - left).collect();
        let most = size.iter().copied().fold(0.0, f32::max);
        let pad = wide[0].1;
        // В ряд помещаются две вкладки: ряды a b и c d.
        let width = (2.0 * pad + 2.0 * most + 3.0) as usize;
        let shown = painter.tab_places(1.0, &tabs, width);
        assert_eq!(
            shown.iter().map(|place| place.0).collect::<Vec<_>>(),
            [0, 0, 1, 1]
        );
        let tab = crate::draw::base::size(TAB, 1.0) as f32;
        let mut spread = |dragged, gap| painter.tab_spread(1.0, &tabs, width, dragged, gap);
        // Без протяжки и броска - на местах.
        assert_eq!(spread(None, None), vec![(0.0, 0.0); 4]);
        // a протянута к месту перед d: b и c смыкаются, c поднимается в первый ряд, d
        // сдвигается на ширину a.
        let moved = spread(Some(0), Some((3, size[0])));
        near(moved[0], (0.0, 0.0));
        near(moved[1], (pad - shown[1].1, 0.0));
        near(moved[2], (pad + size[1] + 1.0 - shown[2].1, -tab));
        near(moved[3], (pad + size[0] + 1.0 - shown[3].1, 0.0));
        // Вкладка из другой панели перед a: b уходит во второй ряд, c встаёт за ней, d - в новый
        // третий.
        let moved = spread(None, Some((0, size[0])));
        near(moved[0], (pad + size[0] + 1.0 - shown[0].1, 0.0));
        near(moved[1], (pad - shown[1].1, tab));
        near(moved[2], (pad + size[1] + 1.0 - shown[2].1, 0.0));
        near(moved[3], (pad - shown[3].1, tab));
        // Место броска считается по рядам без протянутой a: второй ряд - одна d.
        let slot = painter.tab_slot((7.0, 46.0), 1.0, &tabs, (width, 0), Some(0));
        assert_eq!(slot, 3);
        let slot = painter.tab_slot((7.0, 16.0), 1.0, &tabs, (width, 0), Some(0));
        assert_eq!(slot, 1);
    }

    #[test]
    fn dragged_tab_from_any_of_three_rows_keeps_the_rows_of_its_neighbours() {
        let mut painter = Painter::new();
        let named = |names: &[usize]| -> Vec<Editor> {
            (names.iter())
                .map(|name| editor(&format!("f{name}"), ""))
                .collect()
        };
        let tabs = named(&(0..9).collect::<Vec<_>>());
        let tabs: Vec<&Editor> = tabs.iter().collect();
        let wide = painter.tab_places(1.0, &tabs, 5000);
        let most = (wide.iter())
            .map(|&(_, left, right)| right - left)
            .fold(0.0, f32::max);
        let pad = wide[0].1;
        // В ряд помещаются три вкладки: три ряда по три.
        let width = (2.0 * pad + 3.0 * most + 3.0) as usize;
        let tab = crate::draw::base::size(TAB, 1.0) as f32;
        // Открытое место шириной вкладки "f9".
        let spare = painter.tab_places(1.0, &[&named(&[9])[0]], 5000)[0];
        let room = spare.2 - spare.1;
        let shown = painter.tab_places(1.0, &tabs, width);
        for from in 0..3 {
            // Протянута вторая вкладка ряда `from`.
            let dragged = 3 * from + 1;
            assert_eq!(shown[dragged].0, from);
            // Соседи - в обычной раскладке без протянутой вкладки, с открытым местом перед
            // вкладкой `slot` (в конце - без места).
            let check = |painter: &mut Painter, slot: Option<usize>| {
                let mut order: Vec<_> = (0..9).filter(|&index| index != dragged).collect();
                if let Some(slot) = slot {
                    let at = order.iter().position(|&index| index >= slot);
                    order.insert(at.unwrap_or(order.len()), 9);
                }
                let laid = named(&order);
                let laid = painter.tab_places(1.0, &laid.iter().collect::<Vec<_>>(), width);
                let gap = slot.map(|slot| (slot, room));
                let moved = painter.tab_spread(1.0, &tabs, width, Some(dragged), gap);
                for (at, &index) in order.iter().enumerate().filter(|(_, index)| **index < 9) {
                    let (row, left, _) = shown[index];
                    let (dx, dy) = moved[index];
                    let to = (row as f32 + dy / tab, left + dx);
                    assert_eq!(
                        to,
                        (laid[at].0 as f32, laid[at].1),
                        "{from} {slot:?} {index}"
                    );
                }
            };
            check(&mut painter, None);
            for slot in [0, 1, 4, 5, 7, 8] {
                check(&mut painter, Some(slot));
            }
            // Открытое место - на видимом ряду под указателем.
            for row in 0..3 {
                let y = f64::from(TABS_TOP + (row as f32 + 0.5) * tab);
                let strip = (width, 0);
                let slot = painter.tab_slot((7.0, y), 1.0, &tabs, strip, Some(dragged));
                let gap = Some((slot, room));
                let moved = painter.tab_spread(1.0, &tabs, width, Some(dragged), gap);
                let landed = shown[slot].0 as f32 + moved[slot].1 / tab;
                assert_eq!(landed, row as f32, "{from} {row}");
            }
        }
    }

    #[test]
    fn rows_fill_in_order_whatever_row_the_shown_tab_is_in() {
        let mut painter = Painter::new();
        let tabs: Vec<_> = (0..8).map(|name| editor(&format!("f{name}"), "")).collect();
        let tabs: Vec<&Editor> = tabs.iter().collect();
        let wide = painter.tab_places(1.0, &tabs, 5000);
        let most = (wide.iter())
            .map(|&(_, left, right)| right - left)
            .fold(0.0, f32::max);
        let pad = wide[0].1;
        // В ряд помещаются три вкладки: ряды по три, в последнем две.
        let width = (2.0 * pad + 3.0 * most + 3.0) as usize;
        let height = tabs_height(1.0, 3);
        let mut pixels = vec![0; width * height];
        let mut drawn = |active: usize| -> Vec<Rect> {
            let area = Area {
                left: 0,
                top: 0,
                width,
                height,
            };
            painter.begin();
            let mut canvas = Canvas::new(&mut pixels, width, area);
            painter.tabs(
                &mut canvas,
                1.0,
                &tabs,
                (active, 0, 0),
                true,
                (&[], None),
                None,
            );
            (0..tabs.len())
                .map(|index| painter.hits().find(Target::Tab(index, false)).unwrap().rect)
                .collect()
        };
        let first = drawn(0);
        // Показанная вкладка в первом, втором и третьем ряду: ряды те же.
        for active in [1, 4, 7] {
            assert_eq!(drawn(active), first, "{active}");
        }
        let tab = crate::draw::base::size(TAB, 1.0) as i32;
        for (index, rect) in first.iter().enumerate() {
            assert_eq!(
                rect.top,
                TABS_TOP as i32 + (index / 3) as i32 * tab,
                "{index}"
            );
            // Вкладка ряда начинается у края полосы или сразу за соседкой слева.
            let left = match index % 3 {
                0 => pad,
                _ => first[index - 1].right() + 1.0,
            };
            assert!((rect.left - left).abs() < 0.01, "{index}");
        }
    }

    #[test]
    fn tab_is_found_by_the_width_of_its_name() {
        let mut painter = Painter::new();
        let tabs = [editor("ab.rs", ""), editor("c", "")];
        let tabs: Vec<&Editor> = tabs.iter().collect();
        // Имена файлов теста начинаются с общего префикса: ширина считается по полному имени.
        let name = tabs[0]
            .buffer()
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy();
        let first = f64::from(
            painter.measure(Face::Body, name, 1.0)
                + TAB_LEFT
                + 2.0 * GAP
                + 16.0
                + CLOSE
                + TAB_RIGHT,
        );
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
            painter.tabs(&mut canvas, 1.0, &tabs, places, true, (&[], None), None);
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

        // Полоса, в которую помещается одна вкладка: вторая уходит в следующий ряд, ряды не
        // зависят от показанной вкладки.
        let narrow = first as usize + 13;
        assert_eq!(rows(&painter.tab_places(1.0, &tabs, narrow)), 2);
        assert_eq!(rows(&painter.tab_places(1.0, &tabs, 5000)), 1);
        assert_eq!(rows(&painter.tab_places(1.0, &[], 5000)), 1);
        for active in 0..2 {
            assert_eq!(
                at(&mut painter, (7.0, 10.0), (narrow, 0, active)),
                Some((0, false))
            );
            assert_eq!(
                at(&mut painter, (7.0, 40.0), (narrow, 0, active)),
                Some((1, false))
            );
        }
        assert_eq!(
            at(&mut painter, (7.0, 10.0), (narrow, 1, 0)),
            Some((1, false))
        );
        // Вкладка шире полосы занимает свой ряд одна.
        assert_eq!(rows(&painter.tab_places(1.0, &tabs, 1)), 2);
    }

    #[test]
    fn only_the_tab_under_the_pointer_gets_the_tip() {
        let mut painter = Painter::new();
        let tabs = [editor("a.rs", ""), editor("b.rs", "")];
        let tabs: Vec<&Editor> = tabs.iter().collect();
        let area = Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 40,
        };
        let mut pixels = vec![0; 1000 * 40];
        let second = Target::Tab(1, false);
        painter.hover(second);
        painter.begin();
        let canvas = &mut Canvas::new(&mut pixels, 1000, area);
        let tip = Some("src/b.rs");
        painter.tabs(canvas, 1.0, &tabs, (0, 0, 0), true, (&[], None), tip);
        let tip_of = |target| painter.hits().find(target).and_then(|hit| hit.tip.clone());
        assert_eq!(tip_of(second), Some(Tip::Text("src/b.rs".into())));
        assert_eq!(tip_of(Target::Tab(0, false)), None);
    }
}
