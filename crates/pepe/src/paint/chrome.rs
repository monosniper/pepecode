//! Раскладка окна на части, отрисовка панели файлов и вкладок.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use pepe_core::{Editor, Tree};

use super::{
    Area, Canvas, Face, FieldSpot, Input, Painter, Rect, Target,
    button::Ghost,
    field::{Frame, Look},
    hits::Role,
    icons,
    list::{ListRow, Mark, Under, visible_rows},
};
use super::{Icon, Size, float::Lift};

/// Зазор между рамой и островами (`space-1-5`); он же - граница, за которую тянут панель.
pub(super) const SPACE: f32 = 6.0;
/// Отступ над первой строкой текста на листе редактора и над верхним рядом вкладок.
const SHEET_TOP: f32 = 6.0;
const TABS_TOP: f32 = 6.0;
/// Скругление нижних углов листа редактора (`radius-sheet`).
const SHEET_RADIUS: f32 = 8.0;

/// Наибольшее число рядов вкладок на экране.
pub const TAB_ROWS: usize = 3;
/// Вкладка при масштабе 1: высота (стоит на нижней кромке ряда высотой `size-head`), отступы
/// слева и справа, место знака закрытия.
const TAB: f32 = 30.0;
const TAB_LEFT: f32 = 12.0;
const TAB_RIGHT: f32 = 4.0;
const CLOSE: f32 = 18.0;
/// Место значка в строке и промежуток после значка или стрелки.
const ICON: f32 = 16.0;
const GAP: f32 = 6.0;
/// Буква git-состояния в строке дерева: место и отступ от правого края строки.
const GIT: f32 = 12.0;
const GIT_RIGHT: f32 = 8.0;
/// Кнопки шапки и подвала панели: высота (`size-control-sm`) и отступ внутри.
const BUTTON: f32 = 24.0;
/// Полоска спрятанной панели файлов у левого края окна.
const RAIL: f32 = 30.0;
const SEGMENT_PAD: f32 = 8.0;
/// Надпись кнопки настроек в подвале панели.
const SETTINGS: &str = "Настройки";
/// Волосяная черта на раме (`line-hair`): доля `text` из 255.
const HAIR: u32 = 0x17;

/// Части окна.
pub struct Layout {
    /// Заголовок окна: сверху, во всю ширину.
    pub title: Area,
    /// Панель файлов: слева на раме, между заголовком и строкой статуса.
    pub panel: Area,
    /// Полоска спрятанной панели у левого края окна; без неё ширина нулевая.
    pub rail: Area,
    /// Ряды вкладок: верх острова редактора, на раме.
    pub tabs: Area,
    /// Лист острова редактора под вкладками: отступ над текстом, колонка авторов, редактор,
    /// предпросмотр; нижние углы скруглены.
    pub sheet: Area,
    /// Колонка авторов строк: слева от редактора; без неё ширина нулевая.
    pub blame: Area,
    /// Редактор: текст файла.
    pub pane: Area,
    /// Предпросмотр Markdown справа от редактора; без него ширина нулевая.
    pub preview: Area,
    /// Строка статуса: снизу, во всю ширину.
    pub status: Area,
    /// Полоса над просмотром файла не с текстом, над редактором; без неё высота нулевая.
    pub bar: Area,
    /// Предпросмотр - отдельный остров справа от острова редактора (таблица CSV).
    pub island: bool,
    /// Остров редактора целиком: вкладки, лист и остров предпросмотра.
    pub own: Area,
    /// Остров другой панели редактора; без неё ширина нулевая.
    pub other: Area,
}

/// Состояние границы, которую тянут мышью.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    /// Под указателем.
    Lit,
    /// Её тянут.
    Drag,
}

/// Две панели редактора: доля левой в месте под редактор и раскладывается ли правая.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Halves {
    pub share: f32,
    pub right: bool,
}

impl Layout {
    /// Та же раскладка с предпросмотром отдельным островом: он во всю высоту между заголовком
    /// и строкой статуса, остров редактора (вкладки и лист) уже на его ширину и зазор.
    pub fn with_island(mut self, scale: f32) -> Self {
        if self.preview.width == 0 {
            return self;
        }
        let gap = super::size(SPACE, scale).min(self.pane.width);
        let aside = self.preview.width;
        self.tabs.width -= aside + gap;
        self.sheet.width -= aside + gap;
        self.pane.width -= gap;
        self.preview = Area {
            left: self.sheet.left + self.sheet.width + gap,
            top: self.panel.top,
            width: aside,
            height: self.panel.height,
        };
        self.island = true;

        self
    }

    /// Та же раскладка с полосой над просмотром: она встаёт на место отступа над текстом,
    /// редактор - под ней.
    pub fn with_view_bar(mut self, scale: f32) -> Self {
        let top = self.sheet.top;
        let bottom = self.pane.top + self.pane.height;
        let height = super::size(super::VIEW_BAR, scale).min(bottom - top);
        self.bar = Area {
            left: self.pane.left,
            top,
            width: self.pane.width,
            height,
        };
        self.pane.top = top + height;
        self.pane.height = bottom - self.pane.top;

        self
    }
}

/// Раскладка окна при панели файлов шириной `panel` (ноль - панель спрятана; `rail` - на её
/// месте полоска с кнопкой, которая её возвращает), вкладках
/// в `tab_rows` рядов и колонке авторов строк шириной `blame` (ноль - колонки нет); в узком окне
/// панель занимает не больше его половины. Панель и остров редактора стоят на раме с зазорами.
/// При двух панелях (`halves`) место под редактор делится зазором: раскладка - одной из них.
#[allow(clippy::too_many_arguments)]
pub fn layout(
    width: usize,
    height: usize,
    scale: f32,
    panel: f32,
    rail: bool,
    tab_rows: usize,
    blame: f32,
    preview: f32,
    halves: Option<Halves>,
) -> Layout {
    let title = super::title_height(scale).min(height);
    let status = super::size(super::STATUS, scale).min(height - title);
    let middle = height - title - status;
    let gap = super::size(SPACE, scale);
    let panel = ((panel * scale) as usize).min(width / 2);
    let rail = match panel == 0 && rail {
        true => super::size(RAIL, scale).min(width / 2),
        false => 0,
    };
    let island = match (panel, rail) {
        (0, 0) => gap,
        (0, rail) => rail,
        (panel, _) => 2 * gap + panel,
    };
    let room = width.saturating_sub(island + gap);
    let (island, room, other) = match halves {
        Some(Halves { share, right }) => {
            let rest = room.saturating_sub(gap);
            let left = ((rest as f32 * share).round() as usize).min(rest);
            let (first, second) = ((island, left), (island + left + gap, rest - left));
            let ((island, room), other) = if right {
                (second, first)
            } else {
                (first, second)
            };

            (island, room, other)
        }
        None => (island, room, (0, 0)),
    };
    let tabs = tabs_height(scale, tab_rows).min(middle);
    let pad = super::size(SHEET_TOP, scale).min(middle - tabs);
    let below = middle - tabs - pad;
    let blame = ((blame * scale) as usize).min(room / 2);
    // Предпросмотр Markdown занимает долю `preview` места редактора справа.
    let rest = room - blame;
    let aside = (rest as f32 * preview.clamp(0.0, 1.0)) as usize;
    let editor = rest - aside;
    let area = |left, top, width, height| Area {
        left,
        top,
        width,
        height,
    };
    let text = title + tabs + pad;

    Layout {
        title: area(0, 0, width, title),
        panel: area(gap.min(width), title, panel, middle),
        rail: area(0, title, rail, middle),
        tabs: area(island.min(width), title, room, tabs),
        sheet: area(island.min(width), title + tabs, room, middle - tabs),
        blame: area(island.min(width), text, blame, below),
        pane: area(island.min(width) + blame, text, editor, below),
        preview: area(island.min(width) + blame + editor, text, aside, below),
        status: area(0, height - status, width, status),
        bar: area(island.min(width), title + tabs, 0, 0),
        island: false,
        own: area(island.min(width), title, room, middle),
        other: area(
            other.0.min(width),
            title,
            other.1,
            middle * usize::from(other.1 > 0),
        ),
    }
}

/// Зазор между островами двух панелей редактора: левый край и ширина; без второй панели - нет.
pub fn pane_gap(layout: &Layout) -> Option<(usize, usize)> {
    let (own, other) = (layout.own, layout.other);
    if other.width == 0 {
        return None;
    }
    let (left, right) = match own.left < other.left {
        true => (own, other),
        false => (other, own),
    };
    let from = left.left + left.width;

    Some((from, right.left.saturating_sub(from)))
}

/// Ширина панели файлов при масштабе 1, если её правую границу ведут к точке `x` окна.
pub fn panel_width(x: f64, scale: f32) -> f32 {
    (x / f64::from(scale)) as f32 - 1.5 * SPACE
}

/// Высота рядов вкладок: над верхним рядом отступ, ряды стоят вплотную.
fn tabs_height(scale: f32, rows: usize) -> usize {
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

/// Число строк дерева, помещающихся в панель высотой `height`.
pub fn tree_page(height: usize, scale: f32) -> f64 {
    height as f64 / row_height(scale) as f64
}

/// Высота строки дерева, списка и шапки панели (`size-row`).
pub fn row_height(scale: f32) -> usize {
    super::size(super::ROW, scale)
}

/// Высота подвала панели (`size-head`).
pub fn footer_height(scale: f32) -> usize {
    super::size(super::HEAD, scale)
}

impl Painter {
    /// Ширины вкладок: имя файла с отступами и местом знака закрытия.
    fn tab_sizes(&mut self, scale: f32, tabs: &[Editor]) -> Vec<f32> {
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
                let half = (3.0 * scale).round();
                super::title::cross(canvas, mark, half, scale, color);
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

    /// Рисует раму вокруг островов: зазоры у панели, островов редактора и предпросмотра, отступ
    /// над текстом на листе и скругление нижних углов листа; у второй панели (`other`) - её лист.
    /// Холст - всё окно.
    pub fn islands(
        &self,
        canvas: &mut Canvas,
        scale: f32,
        layout: &Layout,
        other: Option<&Layout>,
    ) {
        let theme = self.theme;
        let panel = layout.panel;
        let (top, height) = (panel.top as i32, panel.height);
        // Острова предпросмотра и другой панели рисуют себя сами вместе с рамой под скруглением.
        let mut spans = vec![(layout.sheet.left, layout.sheet.left + layout.sheet.width)];
        if layout.island {
            spans.push((
                layout.preview.left,
                layout.preview.left + layout.preview.width,
            ));
        }
        if layout.other.width > 0 {
            spans.push((layout.other.left, layout.other.left + layout.other.width));
        }
        spans.sort_unstable();
        canvas.fill(0.0, panel.left as f32, top, height, theme.chrome);
        let mut from = panel.left + panel.width;
        for (left, right) in spans
            .into_iter()
            .chain([(canvas.area.width, canvas.area.width)])
        {
            canvas.fill(from as f32, left as f32, top, height, theme.chrome);
            from = right;
        }
        for layout in std::iter::once(layout).chain(other) {
            let sheet = layout.sheet;
            let (left, right) = (sheet.left as f32, (sheet.left + sheet.width) as f32);
            let pad = layout.pane.top - sheet.top;
            canvas.fill(left, right, sheet.top as i32, pad, theme.background);
            let radius = SHEET_RADIUS * scale;
            let bottom = (sheet.top + sheet.height) as f32 - radius;
            canvas.fillet((left + radius, bottom), radius, (-1.0, 1.0), theme.chrome);
            canvas.fillet((right - radius, bottom), radius, (1.0, 1.0), theme.chrome);
        }
    }

    /// Рисует границу в зазоре `gap` (левый край, ширина, верх, высота): черта посередине под
    /// указателем (`grip`) и пока её тянут (`tip` - подпись ширины и что даст двойной щелчок
    /// рядом справа). Холст - всё окно.
    pub fn splitter(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, gap, top, height): (usize, usize, usize, usize),
        grip: Grip,
        tip: Option<(&str, &str)>,
    ) {
        let theme = self.theme;
        let color = match grip {
            Grip::Lit => theme.strong,
            Grip::Drag => theme.dim,
        };
        let (line, inset) = (super::size(2.0, scale), super::size(12.0, scale));
        let x = (left + gap.saturating_sub(line) / 2) as f32;
        let tall = height.saturating_sub(2 * inset);
        canvas.round(
            (x, x + line as f32),
            (top + inset) as i32,
            tall,
            line as f32 / 2.0,
            color,
        );
        let Some((width, hint)) = tip else {
            return;
        };
        let (pad, space) = (8.0 * scale, 6.0 * scale);
        let wide = self.measure(Face::Mono, width, scale)
            + space
            + self.measure(Face::Caption, hint, scale);
        let tip_height = super::size(24.0, scale);
        let rect = Rect {
            left: (left as f32 + 12.0 * scale).round(),
            top: (top + height / 2) as i32 - tip_height as i32 / 2,
            width: (wide + 2.0 * pad).round(),
            height: tip_height,
        };
        self.float(canvas, scale, rect, super::float::Lift::Chip);
        let x = rect.left + pad;
        let at = (x, Face::Mono.centered(rect.top, tip_height, scale));
        let wrote = self.write(canvas, scale, Face::Mono, width, at, theme.text);
        let at = (
            x + wrote + space,
            Face::Caption.centered(rect.top, tip_height, scale),
        );
        self.write(canvas, scale, Face::Caption, hint, at, theme.dim);
    }

    /// Рисует полоску спрятанной панели на месте `rail` холста всего окна: сверху кнопка-значок
    /// "Файлы", внизу - "Настройки" (кнопка подвала спрятанной панели); под указателем -
    /// подсказка с клавишей справа от кнопки.
    pub fn rail(&mut self, canvas: &mut Canvas, scale: f32, rail: Area) {
        if rail.width == 0 {
            return;
        }
        let side = super::size(BUTTON, scale);
        let space = super::size(SPACE, scale);
        let left = rail.left as f32 + (rail.width.saturating_sub(side) / 2) as f32;
        let place = |top: usize| Rect {
            left,
            top: top as i32,
            width: side as f32,
            height: side,
        };
        let files = place(rail.top + space);
        let setup = place((rail.top + rail.height).saturating_sub(space + side));
        self.rail_button(
            canvas,
            scale,
            files,
            (Icon::Folder, Target::Rail),
            ("Файлы", "· Alt+1"),
        );
        let tip = ("Настройки", "· Ctrl+,");
        self.rail_button(canvas, scale, setup, (Icon::Sliders, Target::Footer), tip);
    }

    /// Кнопка полоски спрятанной панели на месте `rect` и подсказка `(имя, клавиша)` справа от
    /// неё под указателем.
    fn rail_button(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rect: Rect,
        (icon, target): (Icon, Target),
        (name, key): (&str, &str),
    ) {
        let theme = self.theme;
        let ghost = Ghost {
            rect,
            radius: 4.0,
            surface: theme.chrome,
            target,
            role: Role::Button,
            disabled: false,
        };
        self.icon_button(canvas, scale, icon, ghost, false);
        if self.hover != target {
            return;
        }
        let (pad, space) = (8.0 * scale, 6.0 * scale);
        let wide = self.measure(Face::Caption, name, scale)
            + space
            + self.measure(Face::Caption, key, scale);
        let tip = Rect {
            left: (rect.right() + space).round(),
            top: rect.top,
            width: (wide + 2.0 * pad).round(),
            height: rect.height,
        };
        let mut over = canvas.above(super::Layer::Over);
        self.float(&mut over, scale, tip, super::float::Lift::Chip);
        let at = (
            tip.left + pad,
            Face::Caption.centered(tip.top, rect.height, scale),
        );
        let wrote = self.write(&mut over, scale, Face::Caption, name, at, theme.text);
        let at = (at.0 + wrote + space, at.1);
        self.write(&mut over, scale, Face::Caption, key, at, theme.dim);
    }

    /// Рисует список в панели файлов: строки `rows` (подпись и файл, о котором строка; пустой
    /// путь - строка не о файле) начиная с `top`, строка `picked` выделена.
    pub fn list<'a>(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rows: impl Iterator<Item = (&'a str, &'a Path)>,
        picked: usize,
        top: f64,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let row_height = row_height(scale);
        let left = SPACE * scale;
        let mut visible = visible_rows(top, row_height, height, usize::MAX).peekable();
        let first = visible.peek().map_or(0, |&(row, _)| row);
        for ((row, (text, path)), (_, y)) in rows.enumerate().skip(first).zip(visible) {
            let line = Rect {
                left: 0.0,
                top: y,
                width: width as f32,
                height: row_height,
            };
            let mark = match row == picked {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let ink = self.list_row(
                canvas,
                scale,
                ListRow {
                    hit: line,
                    fill: Rect {
                        left,
                        width: width as f32 - 2.0 * left,
                        ..line
                    },
                    target: Target::Row(row),
                    role: Role::Item,
                    mark,
                    under: Under::Frame,
                },
            );
            // Строка о файле начинается со значка его типа.
            let name = path.file_name().map(|name| name.to_string_lossy());
            let indent = match name {
                Some(name) => {
                    let color = self.file_color(&name, ink.faint);
                    let sign = icons::file(&name);
                    self.row_icon(canvas, scale, sign, (left, y, row_height), color)
                }
                None => left,
            };
            let top = Face::Body.centered(y, row_height, scale);
            self.write(canvas, scale, Face::Body, text, (indent, top), theme.text);
        }
    }

    /// Рисует панель файлов: видимые строки дерева. Выбранная строка выделена, пока панель
    /// принимает клавиши (`focused`), строка файла `shown` - без фокуса; имена из `marked`
    /// написаны цветом изменённого, с буквой M справа. Поле имени `edit` стоит в своей строке.
    pub fn tree(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (tree, edit): (&Tree, Option<TreeEdit>),
        shown: Option<&Path>,
        focused: bool,
        marked: &HashSet<PathBuf>,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let row_height = row_height(scale);
        let selected = focused.then(|| tree.selected()).flatten();
        let row_left = SPACE * scale;
        let place = (row_left, width as f32 - row_left);
        let hair = super::on_frame(&theme, HAIR);
        let step = (ICON + GAP) * scale;
        let total = tree.nodes().len() + edit.map_or(0, |edit| edit.extra());
        for (line, top) in visible_rows(tree.top(), row_height, height, total) {
            let slot = edit.map_or(Slot::Node(line), |edit| edit.slot(line));
            let (index, depth) = match slot {
                Slot::Node(index) => (Some(index), tree.nodes()[index].depth),
                _ => (None, edit.map_or(0, |edit| edit.depth)),
            };
            // Направляющие уровней вложенности.
            for level in 0..depth {
                let x = (row_left + level as f32 * step + (ICON / 2.0 - 1.0) * scale).round();
                canvas.fill(x, x + scale.round().max(1.0), top, row_height, hair);
            }
            let left = row_left + depth as f32 * step;
            let icon_top = Size::S16.top(top, row_height, scale);
            let text_left = left + 2.0 * step;
            let Some(index) = index else {
                match (slot, edit) {
                    (Slot::New, Some(edit)) => {
                        let sign = match edit.new == Some(true) {
                            true => Icon::Folder,
                            false => icons::file(edit.input.text),
                        };
                        self.icons.draw(
                            canvas,
                            scale,
                            sign,
                            Size::S16,
                            (left + step, icon_top),
                            theme.dim,
                        );
                        self.tree_field(canvas, scale, (text_left, place.1, top), edit);
                    }
                    (_, Some(edit)) => self.tree_error(canvas, scale, (left + step, top), edit),
                    _ => {}
                }
                continue;
            };
            let node = &tree.nodes()[index];
            let renamed = edit.filter(|edit| edit.new.is_none() && edit.at == index);
            let line_rect = Rect {
                left: 0.0,
                top,
                width: width as f32,
                height: row_height,
            };
            if renamed.is_none() {
                let mark = match () {
                    _ if selected == Some(index) => Mark::Picked,
                    _ if shown == Some(&node.path) => Mark::Shown,
                    _ => Mark::Plain,
                };
                let row = ListRow {
                    hit: line_rect,
                    fill: Rect {
                        left: place.0,
                        width: place.1 - place.0,
                        ..line_rect
                    },
                    target: Target::Row(index),
                    role: Role::Item,
                    mark,
                    under: Under::Frame,
                };
                self.list_row(canvas, scale, row);
            }
            let name = node.name();
            let sign = match (node.dir, node.open) {
                (true, true) => Icon::FolderOpen,
                (true, false) => Icon::Folder,
                _ => icons::file(&name),
            };
            if node.dir {
                let chevron = if node.open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                self.icons.draw(
                    canvas,
                    scale,
                    chevron,
                    Size::S16,
                    (left, icon_top),
                    theme.dim,
                );
            }
            let color = match node.dir {
                true => theme.dim,
                false => self.file_color(&name, theme.dim),
            };
            self.icons.draw(
                canvas,
                scale,
                sign,
                Size::S16,
                (left + step, icon_top),
                color,
            );
            if let Some(edit) = renamed {
                self.tree_field(canvas, scale, (text_left, place.1, top), edit);
                continue;
            }
            let changed = marked.contains(&node.path);
            let color = if changed { theme.modified } else { theme.text };
            let text_top = Face::Body.centered(top, row_height, scale);
            // Имя не заходит на букву git-состояния и край строки.
            let end = match changed {
                true => place.1 - (GIT_RIGHT + GIT + GAP) * scale,
                false => place.1 - GIT_RIGHT * scale,
            };
            let name = self.fit(Face::Body, &name, end - text_left, scale);
            let named = self.write(
                canvas,
                scale,
                Face::Body,
                &*name,
                (text_left, text_top),
                color,
            );
            if changed {
                let letter = place.1 - (GIT_RIGHT + GIT) * scale;
                let laid = self.measure(Face::Small, "M", scale);
                let at = (
                    letter + (GIT * scale - laid) / 2.0,
                    Face::Small.centered(top, row_height, scale),
                );
                self.write(canvas, scale, Face::Small, "M", at, theme.modified);
            }
            // Файл с замечаниями и каталоги над ним подчёркнуты волной.
            if let Some(color) = self.wave_color(&node.path, node.dir) {
                let bottom = text_top + Face::Body.line(scale) as i32;
                super::wave(canvas, text_left, text_left + named, bottom, scale, color);
            }
        }
    }

    /// Поле имени в строке дерева с верхом `top` от `left` до `right`
    /// (`size-inline-control`, утоплено, в рамке; с ошибкой - рамка `error`).
    fn tree_field(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, right, top): (f32, f32, i32),
        edit: TreeEdit,
    ) {
        let (row, inline) = (row_height(scale), super::size(super::INLINE, scale));
        let pad = super::FIELD_PAD * scale;
        let spot = FieldSpot {
            rect: Rect {
                left,
                top: top + (row as i32 - inline as i32) / 2,
                width: (right - left).max(1.0),
                height: inline,
            },
            text: (left + pad, (right - left - 2.0 * pad).max(1.0)),
            face: Face::Mono,
            frame: Some(Frame {
                radius: 4.0,
                under: self.theme.chrome,
            }),
        };
        let look = Look {
            id: 0,
            focus: true,
            error: edit.error.is_some(),
        };
        self.input_field(canvas, scale, spot, edit.input, look);
    }

    /// Строка ошибки под полем имени: значок и текст цветом `error` от `left`, верх `top`.
    fn tree_error(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, top): (f32, i32),
        edit: TreeEdit,
    ) {
        let (theme, row) = (self.theme, row_height(scale));
        let text = edit.error.unwrap_or_default();
        let icon_top = Size::S16.top(top, row, scale);
        self.icons.draw(
            canvas,
            scale,
            Icon::Warning,
            Size::S16,
            (left, icon_top),
            theme.error,
        );
        let at = (
            left + (ICON + GAP) * scale,
            Face::Caption.centered(top, row, scale),
        );
        let room = canvas.area.width as f32 - SPACE * scale - at.0;
        let text = self.fit(Face::Caption, text, room, scale);
        self.write(canvas, scale, Face::Caption, &*text, at, theme.error);
    }
}

/// Поле имени в строке дерева: новое под каталогом или новое имя строки.
#[derive(Clone, Copy)]
pub struct TreeEdit<'a> {
    /// Строка поля среди показанных: у переименования - строка дерева, у нового - следующая
    /// за его каталогом (у корня - первая).
    pub at: usize,
    /// Новое: папка ли (`Some(true)`); `None` - переименование.
    pub new: Option<bool>,
    /// Уровень вложенности нового.
    pub depth: usize,
    pub input: Input<'a>,
    /// Ошибка под полем.
    pub error: Option<&'a str>,
}

/// Что в показанной строке дерева с полем имени.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    /// Строка дерева с этим номером.
    Node(usize),
    /// Строка нового.
    New,
    /// Ошибка под полем.
    Error,
}

impl TreeEdit<'_> {
    /// Сколько строк поле добавляет к дереву: строку нового и строку ошибки.
    fn extra(&self) -> usize {
        usize::from(self.new.is_some()) + usize::from(self.error.is_some())
    }

    /// Что в показанной строке `line`.
    fn slot(&self, line: usize) -> Slot {
        match line {
            _ if line < self.at => Slot::Node(line),
            _ if line == self.at && self.new.is_some() => Slot::New,
            _ if line == self.at => Slot::Node(line),
            _ if line == self.at + 1 && self.error.is_some() => Slot::Error,
            _ => Slot::Node(line - self.extra()),
        }
    }
}

/// Шапка панели файлов: переключатель того, что в панели (надписи и счётчики, включённый
/// `on`), и кнопка нового файла справа.
#[derive(Clone, Copy)]
pub struct Head<'a> {
    pub segments: &'a [(String, Option<usize>)],
    pub on: usize,
    pub add: bool,
}

/// Нажимаемое место шапки панели.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeadSpot {
    Segment(usize),
    Add,
    /// Спрятать панель файлов в полоску у края окна.
    Hide,
}

impl Painter {
    /// Левый и правый край каждого сегмента переключателя шапки.
    fn segments(&mut self, scale: f32, head: Head) -> Vec<(f32, f32)> {
        let mut left = SPACE * scale;
        (head.segments.iter())
            .map(|(label, count)| {
                let mut width = 2.0 * SEGMENT_PAD * scale + self.measure(Face::Label, label, scale);
                if let Some(count) = count {
                    width += GAP * scale + self.measure(Face::Small, count.to_string(), scale);
                }
                let place = (left, left + width);
                left += width + 2.0 * scale;

                place
            })
            .collect()
    }

    /// Левый край кнопки нового файла в шапке шириной `width`.
    fn add_left(width: usize, scale: f32) -> f32 {
        width as f32 - (SPACE + 2.0 * BUTTON + GAP) * scale
    }

    /// Рисует шапку панели файлов: переключатель (включённый сегмент на подложке) и кнопку
    /// нового файла.
    pub fn header(&mut self, canvas: &mut Canvas, scale: f32, head: Head) {
        let theme = self.theme;
        let width = canvas.area.width;
        let height = super::size(super::HEAD, scale);
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let side = super::size(BUTTON, scale);
        let top = (height - side) as i32 / 2;
        // Переключатель из одного варианта не показывается.
        let shown = if head.segments.len() > 1 {
            head.segments
        } else {
            &[]
        };
        let places = self.segments(scale, head);
        for (index, ((label, count), place)) in shown.iter().zip(places).enumerate() {
            let ghost = Ghost {
                rect: Rect {
                    left: place.0,
                    top,
                    width: place.1 - place.0,
                    height: side,
                },
                radius: 6.0,
                surface: theme.chrome,
                target: Target::Head(HeadSpot::Segment(index)),
                role: Role::Toggle,
                // Щелчок по показанному дереву ничего не делает.
                disabled: index == 0 && index == head.on,
            };
            let color = self.ghost(canvas, scale, ghost, index == head.on, theme.muted);
            let left = place.0 + SEGMENT_PAD * scale;
            let at = (left, Face::Label.centered(top, side, scale));
            let written = self.write(canvas, scale, Face::Label, label, at, color);
            if let Some(count) = count {
                let at = (
                    left + written + GAP * scale,
                    Face::Small.centered(top, side, scale),
                );
                self.write(canvas, scale, Face::Small, count.to_string(), at, theme.dim);
            }
        }
        if head.add {
            let left = Self::add_left(width, scale);
            let ghost = Ghost {
                rect: Rect {
                    left,
                    top,
                    width: side as f32,
                    height: side,
                },
                radius: 4.0,
                surface: theme.chrome,
                target: Target::Head(HeadSpot::Add),
                role: Role::Button,
                disabled: false,
            };
            let color = self.ghost(canvas, scale, ghost, false, theme.muted);
            let sign = left + (side as f32 - Size::S16.width(scale)) / 2.0;
            let sign_top = Size::S16.top(top, side, scale);
            self.icons.draw(
                canvas,
                scale,
                Icon::Plus,
                Size::S16,
                (sign, sign_top),
                color,
            );
        }
        // Кнопка, прячущая панель, - самая правая; "+" - левее неё.
        let left = width as f32 - (SPACE + BUTTON) * scale;
        let ghost = Ghost {
            rect: Rect {
                left,
                top,
                width: side as f32,
                height: side,
            },
            radius: 4.0,
            surface: theme.chrome,
            target: Target::Head(HeadSpot::Hide),
            role: Role::Button,
            disabled: false,
        };
        let color = self.ghost(canvas, scale, ghost, false, theme.muted);
        let sign = left + (side as f32 - Size::S16.width(scale)) / 2.0;
        let sign_top = Size::S16.top(top, side, scale);
        self.icons.draw(
            canvas,
            scale,
            Icon::ChevronLeft,
            Size::S16,
            (sign, sign_top),
            color,
        );
    }

    /// Рисует подвал панели файлов: волосяная черта сверху и кнопка настроек - значок и
    /// надпись, подсвеченные под указателем; подвал лежит поверх дерева и списка.
    pub fn footer(&mut self, canvas: &mut Canvas, scale: f32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let footer = footer_height(scale);
        let top = height.saturating_sub(footer) as i32;
        canvas.fill(0.0, width as f32, top, footer, theme.chrome);
        let hair = super::on_frame(&theme, HAIR);
        canvas.fill(0.0, width as f32, top, super::size(1.0, scale), hair);
        let (left, right) = self.footer_button(scale);
        let side = super::size(BUTTON, scale);
        let button_top = top + (footer as i32 - side as i32) / 2;
        let ghost = Ghost {
            rect: Rect {
                left,
                top: button_top,
                width: right - left,
                height: side,
            },
            radius: 4.0,
            surface: theme.chrome,
            target: Target::Footer,
            role: Role::Button,
            disabled: false,
        };
        let color = self.ghost(canvas, scale, ghost, false, theme.muted);
        let sign_left = left + SEGMENT_PAD * scale;
        let sign_top = Size::S16.top(top, footer, scale);
        self.icons.draw(
            canvas,
            scale,
            Icon::Sliders,
            Size::S16,
            (sign_left, sign_top),
            color,
        );
        let text_left = sign_left + Size::S16.width(scale) + GAP * scale;
        let at = (text_left, Face::Body.centered(top, footer, scale));
        self.write(canvas, scale, Face::Body, SETTINGS, at, color);
    }

    /// Левый и правый край кнопки настроек в подвале.
    fn footer_button(&mut self, scale: f32) -> (f32, f32) {
        let left = SPACE * scale;
        let inner =
            Size::S16.width(scale) + GAP * scale + self.measure(Face::Body, SETTINGS, scale);

        (left, left + inner + 2.0 * SEGMENT_PAD * scale)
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
    use pepe_core::Entry;

    use super::{super::tests::editor, *};
    use crate::theme::Theme;

    const BACKGROUND: u32 = Theme::DARK.background;
    const STATUS_BACKGROUND: u32 = Theme::DARK.chrome;
    const SHOWN: u32 = Theme::DARK.shown;

    const WIDTH: usize = 1000;
    const HEIGHT: usize = 200;

    #[test]
    fn layout_places_islands_on_the_frame() {
        let Layout {
            panel,
            tabs,
            sheet,
            pane,
            status,
            ..
        } = layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, None);

        // Заголовок 38 сверху, строка статуса 24 во всю ширину снизу, между ними панель и остров
        // редактора с зазорами 6; под вкладками 36 - лист, текст на 6 ниже его верха.
        assert_eq!(
            (panel.left, panel.top, panel.width, panel.height),
            (6, 38, 260, 500)
        );
        assert_eq!(
            (tabs.left, tabs.top, tabs.width, tabs.height),
            (272, 38, 722, 36)
        );
        assert_eq!((sheet.top, sheet.height), (74, 464));
        assert_eq!(
            (pane.left, pane.top, pane.width, pane.height),
            (272, 80, 722, 458)
        );
        assert_eq!(
            (status.left, status.top, status.width, status.height),
            (0, 538, 1000, 24)
        );
        // Узкое и низкое окно: панель не шире половины, части не выше окна.
        let Layout {
            title,
            panel,
            pane,
            status,
            ..
        } = layout(300, 80, 2.0, 260.0, false, 1, 0.0, 0.0, None);
        assert_eq!(
            (title.height, status.height, panel.width, pane.height),
            (76, 4, 150, 0)
        );
        let Layout { pane, .. } = layout(0, 0, 1.0, 260.0, false, 1, 0.0, 0.0, None);
        assert_eq!((pane.width, pane.height), (0, 0));
        // Спрятанная панель: остров редактора от зазора у левого края; три ряда вкладок.
        let Layout { panel, pane, .. } = layout(1000, 562, 1.0, 0.0, false, 3, 0.0, 0.0, None);
        assert_eq!((panel.width, pane.left, pane.width), (0, 6, 988));
        assert_eq!((pane.top, pane.height), (140, 398));
        // Полоска на месте спрятанной панели: остров редактора сразу за ней; у показанной
        // панели полоски нет.
        let Layout { rail, pane, .. } = layout(1000, 562, 1.0, 0.0, true, 1, 0.0, 0.0, None);
        assert_eq!(
            (rail.left, rail.top, rail.width, rail.height),
            (0, 38, 30, 500)
        );
        assert_eq!((pane.left, pane.width), (30, 964));
        let Layout { rail, pane, .. } = layout(1000, 562, 1.0, 260.0, true, 1, 0.0, 0.0, None);
        assert_eq!((rail.width, pane.left), (0, 272));
        // Предпросмотр Markdown делит место редактора пополам.
        // Полоса просмотра 36 встаёт на место отступа над текстом.
        let Layout { bar, pane, .. } =
            layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, None).with_view_bar(1.0);
        assert_eq!(
            (bar.left, bar.top, bar.width, bar.height),
            (272, 74, 722, 36)
        );
        assert_eq!((pane.top, pane.height), (110, 428));
        let Layout { pane, preview, .. } = layout(1000, 562, 1.0, 0.0, false, 1, 0.0, 0.5, None);
        assert_eq!((pane.width, preview.left, preview.width), (494, 500, 494));
        // Таблица - отдельный остров во всю высоту: лист и вкладки уже на остров и зазор.
        let island = layout(1000, 562, 1.0, 0.0, false, 1, 0.0, 0.5, None).with_island(1.0);
        assert!(island.island);
        assert_eq!(
            island.preview.left,
            island.sheet.left + island.sheet.width + 6
        );
        assert_eq!(island.preview.left + island.preview.width, 994);
        assert_eq!(
            (island.preview.top, island.preview.height),
            (island.panel.top, island.panel.height)
        );
        assert_eq!(island.tabs.width, island.sheet.width);
        assert_eq!(island.pane.width + island.blame.width, island.sheet.width);
        assert_eq!(panel_width(278.0 + 9.0, 1.0), 278.0);
    }

    #[test]
    fn splitter_lights_its_line_and_shows_the_width_while_dragged() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: WIDTH,
            height: HEIGHT,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let canvas = &mut Canvas::new(&mut pixels, WIDTH, area);
        painter.splitter(canvas, 1.0, (100, 6, 0, HEIGHT), Grip::Lit, None);
        // Черта 2 посередине зазора, с отступом 12 сверху; подписи нет.
        assert_eq!(pixels[50 * WIDTH + 102], Theme::DARK.strong);
        assert_eq!(pixels[50 * WIDTH + 103], Theme::DARK.strong);
        assert_eq!(pixels[50 * WIDTH + 101], 0);
        assert_eq!(pixels[5 * WIDTH + 102], 0);
        assert!(
            pixels[100 * WIDTH + 120..100 * WIDTH + 200]
                .iter()
                .all(|&pixel| pixel == 0)
        );
        let canvas = &mut Canvas::new(&mut pixels, WIDTH, area);
        let tip = Some(("312 px", "· двойной щелчок - 272"));
        painter.splitter(canvas, 1.0, (100, 6, 0, HEIGHT), Grip::Drag, tip);
        assert_eq!(pixels[50 * WIDTH + 102], Theme::DARK.dim);
        // Подпись - справа от черты на 12, посередине высоты.
        assert!(pixels[100 * WIDTH + 120..100 * WIDTH + 200].contains(&Theme::DARK.raised));
    }

    #[test]
    fn two_panes_share_the_editor_room_across_a_gap() {
        // Место под редактор 722, за вычетом зазора 716: левой - доля 0.5.
        let halves = |right| Some(Halves { share: 0.5, right });
        let left = layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, halves(false));
        let right = layout(1000, 562, 1.0, 260.0, false, 2, 0.0, 0.0, halves(true));
        assert_eq!((left.tabs.left, left.tabs.width), (272, 358));
        assert_eq!((left.pane.left, left.pane.width), (272, 358));
        assert_eq!((right.pane.left, right.pane.width), (636, 358));
        assert_eq!((left.other.left, left.other.width), (636, 358));
        assert_eq!((right.other.left, right.other.width), (272, 358));
        // Ряды вкладок у каждой панели свои.
        assert_eq!((left.pane.top, right.pane.top), (80, 110));
        assert_eq!(pane_gap(&left), Some((630, 6)));
        assert_eq!(pane_gap(&right), Some((630, 6)));
        assert_eq!(
            pane_gap(&layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, None)),
            None
        );
    }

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

    #[test]
    fn active_tab_and_active_tree_row_are_highlighted() {
        let mut painter = Painter::new();
        let tabs = [editor("one", ""), editor("two", "")];
        let area = Area {
            left: 100,
            top: 50,
            // Обе вкладки помещаются в один ряд при любой длине номера процесса в имени файла.
            width: 800,
            height: 36,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let canvas = &mut Canvas::new(&mut pixels, WIDTH, area);
        painter.tabs(
            canvas,
            1.0,
            &tabs,
            (1, 0, 0),
            true,
            &HashSet::new(),
            (&[], None),
        );
        let second = 100 + 6 + painter.tab_sizes(1.0, &tabs)[0] as usize + 1;

        // Вне области ничего не тронуто; ряд на раме, вкладка 30 на его нижней кромке: вторая -
        // цвета листа, с чертой сверху и вогнутым углом слева внизу.
        assert_eq!(pixels[49 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 99], 0);
        assert_eq!(pixels[86 * WIDTH + 100], 0);
        assert_eq!(pixels[50 * WIDTH + 100], STATUS_BACKGROUND);
        assert_eq!(pixels[55 * WIDTH + second + 20], STATUS_BACKGROUND);
        assert_eq!(pixels[56 * WIDTH + second + 20], Theme::DARK.accent);
        assert_eq!(pixels[60 * WIDTH + second + 20], BACKGROUND);
        assert_eq!(pixels[85 * WIDTH + second + 20], BACKGROUND);
        assert_eq!(pixels[85 * WIDTH + second - 1], BACKGROUND);
        assert_eq!(pixels[80 * WIDTH + second - 5], STATUS_BACKGROUND);
        assert_eq!(pixels[56 * WIDTH + 899], STATUS_BACKGROUND);

        let mut tree = Tree::new("/p".into());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        tree.list(
            Path::new("/p"),
            vec![entry("src", true), entry("a.rs", false)],
        );
        let area = Area {
            left: 0,
            top: 0,
            width: 200,
            height: HEIGHT,
        };
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let active = Some(Path::new("/p/a.rs"));
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            (&tree, None),
            active,
            false,
            &HashSet::new(),
        );
        let row = row_height(1.0);
        assert_eq!(row, 24);

        // Подложка строки - на 6 от краёв панели.
        assert_eq!(pixels[0], STATUS_BACKGROUND);
        assert_eq!(pixels[(row + 12) * WIDTH + 2], STATUS_BACKGROUND);
        assert_eq!(pixels[(row + 12) * WIDTH + 100], SHOWN);
        assert_eq!(pixels[(2 * row + 12) * WIDTH + 100], STATUS_BACKGROUND);
        assert_eq!(pixels[200], 0);
        // В первой строке есть текст.
        assert!(
            pixels[10 * WIDTH..][..200]
                .iter()
                .any(|&pixel| pixel != STATUS_BACKGROUND)
        );
        // Строки оставляют места в карте кадра во всю ширину панели.
        let hit = painter.hits().at((2.0, row as f64 * 1.5));
        assert_eq!(hit.map(|hit| hit.target), Some(Target::Row(1)));

        // Новое под каталогом в строке 0 с ошибкой: поле во второй строке, ошибка в третьей,
        // строка файла - в четвёртой.
        let input = Input {
            text: "a.rs",
            caret: Some(4),
            selection: None,
        };
        let edit = TreeEdit {
            at: 1,
            new: Some(false),
            depth: 1,
            input,
            error: Some("a.rs уже есть в этой папке"),
        };
        let slots: Vec<Slot> = (0..4).map(|line| edit.slot(line)).collect();
        assert_eq!(
            slots,
            [Slot::Node(0), Slot::New, Slot::Error, Slot::Node(1)]
        );
        painter.begin();
        let mut pixels = vec![0; WIDTH * HEIGHT];
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            (&tree, Some(edit)),
            active,
            false,
            &HashSet::new(),
        );
        let at = |painter: &Painter, line: usize, x: f64| {
            let hit = painter.hits().at((x, (line * row) as f64 + 12.0));
            hit.map(|hit| (hit.target, hit.role))
        };
        assert_eq!(
            at(&painter, 1, 100.0),
            Some((Target::Field(0), Role::Input))
        );
        assert_eq!(at(&painter, 2, 100.0), None);
        assert_eq!(at(&painter, 3, 100.0), Some((Target::Row(1), Role::Item)));
        // Переименование - на месте строки, без ошибки строк не прибавляется.
        let rename = TreeEdit {
            at: 1,
            new: None,
            error: None,
            ..edit
        };
        let slots: Vec<Slot> = (0..3).map(|line| rename.slot(line)).collect();
        assert_eq!(slots, [Slot::Node(0), Slot::Node(1), Slot::Node(2)]);
        painter.begin();
        painter.tree(
            &mut Canvas::new(&mut pixels, WIDTH, area),
            1.0,
            (&tree, Some(rename)),
            active,
            false,
            &HashSet::new(),
        );
        assert_eq!(
            at(&painter, 1, 100.0),
            Some((Target::Field(0), Role::Input))
        );
        assert_eq!(at(&painter, 0, 100.0), Some((Target::Row(0), Role::Item)));
    }
}
