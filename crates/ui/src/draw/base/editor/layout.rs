//! Раскладка окна на части: панель, острова двух панелей редактора на раме, рама между ними,
//! граница с подписью ширины.

use crate::draw::base::{
    Face, Painter,
    editor::tabs::tabs_height,
    files::tree::RAIL,
    kit::{Area, Canvas},
};

/// Зазор между рамой и островами (`space-1-5`); он же - граница, за которую тянут панель.
pub const SPACE: f32 = 6.0;
/// Отступ над первой строкой текста на листе редактора.
const SHEET_TOP: f32 = 6.0;
/// Скругление нижних углов листа редактора (`radius-sheet`).
pub const SHEET_RADIUS: f32 = 8.0;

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
    /// Полоса над просмотром файла не с текстом или хлебные крошки внизу листа под редактором;
    /// без них высота нулевая.
    pub bar: Area,
    /// Предпросмотр - отдельный остров справа от острова редактора (таблица CSV).
    pub(crate) island: bool,
    /// Остров редактора целиком: вкладки, лист и остров предпросмотра.
    pub own: Area,
    /// Остров другой панели редактора; без неё ширина нулевая.
    pub other: Area,
}

/// Состояние границы, которую тянут мышью.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BorderDrag {
    /// Под указателем.
    Lit,
    /// Её тянут.
    Drag,
}

/// Две панели редактора: доля левой в месте под редактор и раскладывается ли правая.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneSplit {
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
        let gap = crate::draw::base::size(SPACE, scale).min(self.pane.width);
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

    /// Та же раскладка с хлебными крошками: полоса внизу листа под колонкой авторов и
    /// редактором, они - над ней.
    pub fn with_crumbs(mut self, scale: f32) -> Self {
        let (top, bottom) = (self.pane.top, self.pane.top + self.pane.height);
        let height = crate::draw::base::size(crate::draw::base::CRUMBS, scale).min(bottom - top);
        self.bar = Area {
            left: self.blame.left,
            top: bottom - height,
            width: self.blame.width + self.pane.width,
            height,
        };
        for part in [&mut self.blame, &mut self.pane] {
            part.height = bottom - height - top;
        }

        self
    }

    /// Та же раскладка с полосой над просмотром: она встаёт на место отступа над текстом,
    /// редактор - под ней.
    pub fn with_view_bar(mut self, scale: f32) -> Self {
        let top = self.sheet.top;
        let bottom = self.pane.top + self.pane.height;
        let height = crate::draw::base::size(crate::draw::base::VIEW_BAR, scale).min(bottom - top);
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

/// Остров редактора: ряды вкладок сверху и лист под ними, текст - на листе под отступом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Island {
    pub tabs: Area,
    pub sheet: Area,
    pub text: Area,
}

impl Island {
    /// Остров в области `area` с вкладками в `rows` рядов.
    pub fn new(area: Area, scale: f32, rows: usize) -> Island {
        let tabs = tabs_height(scale, rows).min(area.height);
        let pad = crate::draw::base::size(SHEET_TOP, scale).min(area.height - tabs);
        let below = |from: usize| Area {
            top: area.top + from,
            height: area.height - from,
            ..area
        };

        Island {
            tabs: Area {
                height: tabs,
                ..area
            },
            sheet: below(tabs),
            text: below(tabs + pad),
        }
    }
}

/// Остров с предпросмотром справа долей `share` места текста, как в `layout` и `with_island`:
/// остров без него, место предпросмотра и зазор перед предпросмотром в этом месте. Отдельный
/// остров (`apart`, таблица) - во всю высоту острова; остров уже на его ширину и зазор.
pub fn aside(island: Island, share: f32, apart: bool, scale: f32) -> (Island, Area, usize) {
    let text = island.text;
    let aside = (text.width as f32 * share.clamp(0.0, 1.0)) as usize;
    let editor = text.width - aside;
    let mut cut = island;
    if !apart {
        cut.text.width = editor;
        let place = Area {
            left: text.left + editor,
            width: aside,
            ..text
        };
        return (cut, place, 0);
    }
    let gap = crate::draw::base::size(SPACE, scale).min(editor);
    cut.tabs.width -= aside + gap;
    cut.sheet.width -= aside + gap;
    cut.text.width = editor - gap;
    let place = Area {
        left: cut.sheet.left + cut.sheet.width,
        top: island.tabs.top,
        width: gap + aside,
        height: island.sheet.top + island.sheet.height - island.tabs.top,
    };

    (cut, place, gap)
}

/// Делит место под редактор шириной `room` между двумя островами: ширина левого, левый край и
/// ширина правого; `share` - доля левого.
pub fn halves(room: usize, scale: f32, share: f32) -> (usize, (usize, usize)) {
    let gap = crate::draw::base::size(SPACE, scale);
    let rest = room.saturating_sub(gap);
    let left = ((rest as f32 * share).round() as usize).min(rest);

    (left, (left + gap, rest - left))
}

/// Место под редактор в окне шириной `width` при панели файлов шириной `panel` до масштабирования:
/// ширина панели, левый край и ширина места. Между ними и у краёв - рама.
pub fn room(width: usize, scale: f32, panel: f32) -> (usize, (usize, usize)) {
    let gap = crate::draw::base::size(SPACE, scale);
    let panel = ((panel * scale) as usize).min(width / 2);
    let left = if panel == 0 { gap } else { 2 * gap + panel };

    (panel, (left.min(width), width.saturating_sub(left + gap)))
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
    halves: Option<PaneSplit>,
) -> Layout {
    let title = crate::draw::base::title_height(scale).min(height);
    let status = crate::draw::base::size(crate::draw::base::STATUS, scale).min(height - title);
    let middle = height - title - status;
    let gap = crate::draw::base::size(SPACE, scale);
    let (panel, _) = self::room(width, scale, panel);
    let rail = match panel == 0 && rail {
        true => crate::draw::base::size(RAIL, scale).min(width / 2),
        false => 0,
    };
    let island = match (panel, rail) {
        (0, 0) => gap,
        (0, rail) => rail,
        (panel, _) => 2 * gap + panel,
    };
    let room = width.saturating_sub(island + gap);
    let (island, room, other) = match halves {
        Some(PaneSplit { share, right }) => {
            let (left, (from, rest)) = self::halves(room, scale, share);
            let (first, second) = ((island, left), (island + from, rest));
            let ((island, room), other) = if right {
                (second, first)
            } else {
                (first, second)
            };

            (island, room, other)
        }
        None => (island, room, (0, 0)),
    };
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
    let own = area(island.min(width), title, room, middle);
    let Island { tabs, sheet, text } = Island::new(own, scale, tab_rows);
    let (text, below) = (text.top, text.height);

    Layout {
        title: area(0, 0, width, title),
        panel: area(gap.min(width), title, panel, middle),
        rail: area(0, title, rail, middle),
        tabs,
        sheet,
        blame: area(island.min(width), text, blame, below),
        pane: area(island.min(width) + blame, text, editor, below),
        preview: area(island.min(width) + blame + editor, text, aside, below),
        status: area(0, height - status, width, status),
        bar: area(island.min(width), sheet.top, 0, 0),
        island: false,
        own,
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

/// Зазор между панелью файлов и первым островом редактора, за который тянут панель: левый
/// край и ширина; без панели - нет.
pub fn panel_gap(layout: &Layout) -> Option<(usize, usize)> {
    let panel = layout.panel;
    if panel.width == 0 {
        return None;
    }
    let from = panel.left + panel.width;
    let island = match layout.other.width > 0 {
        true => layout.own.left.min(layout.other.left),
        false => layout.own.left,
    };

    Some((from, island.saturating_sub(from)))
}

/// Ширина панели файлов при масштабе 1, если её правую границу ведут к точке `x` окна.
pub fn panel_width(x: f64, scale: f32) -> f32 {
    (x / f64::from(scale)) as f32 - 1.5 * SPACE
}

impl Painter {
    /// Рисует раму вокруг островов: зазоры у панели, островов редактора и предпросмотра, отступ
    /// над текстом на листе и скругление нижних углов листа; у второй панели (`other`) - её лист.
    /// Холст - всё окно.
    pub fn draw_island_frame(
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
        grip: BorderDrag,
        tip: Option<(&str, &str)>,
    ) {
        let theme = self.theme;
        let color = match grip {
            BorderDrag::Lit => theme.strong,
            BorderDrag::Drag => theme.dim,
        };
        let (line, inset) = (
            crate::draw::base::size(2.0, scale),
            crate::draw::base::size(12.0, scale),
        );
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
        let tall = crate::draw::base::size(crate::draw::base::kit::CHIP, scale) as i32;
        let at = (
            (left as f32 + 12.0 * scale),
            (top + height / 2) as i32 - tall / 2,
        );
        self.chip(canvas, scale, at, (Face::Mono, width), hint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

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
        // Крошки 26 внизу листа под колонкой авторов и редактором: отступ над текстом остаётся,
        // текст ниже на крошки не уходит, лист кончается крошками.
        let Layout {
            bar,
            pane,
            blame,
            sheet,
            ..
        } = layout(1000, 562, 1.0, 260.0, false, 1, 40.0, 0.0, None).with_crumbs(1.0);
        assert_eq!(
            (bar.left, bar.top, bar.width, bar.height),
            (272, 512, 722, 26)
        );
        assert_eq!((pane.top, pane.height), (80, 432));
        assert_eq!((blame.top, blame.height), (80, 432));
        assert_eq!(bar.top + bar.height, sheet.top + sheet.height);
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
    fn aside_cuts_the_island_as_the_layout_does() {
        for (share, apart) in [(0.5, false), (0.3, true), (0.85, true)] {
            let laid = layout(1000, 562, 1.5, 0.0, false, 1, 0.0, share, None);
            let laid = if apart { laid.with_island(1.5) } else { laid };
            let island = Island::new(laid.own, 1.5, 1);
            let (cut, place, gap) = aside(island, share, apart, 1.5);
            assert_eq!((cut.tabs, cut.sheet), (laid.tabs, laid.sheet));
            assert_eq!(cut.text.width, laid.pane.width);
            assert_eq!(place.left + gap, laid.preview.left);
            assert_eq!(place.width - gap, laid.preview.width);
            assert_eq!(
                (place.top, place.height),
                (laid.preview.top, laid.preview.height)
            );
        }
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
        painter.splitter(canvas, 1.0, (100, 6, 0, HEIGHT), BorderDrag::Lit, None);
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
        painter.splitter(canvas, 1.0, (100, 6, 0, HEIGHT), BorderDrag::Drag, tip);
        assert_eq!(pixels[50 * WIDTH + 102], Theme::DARK.dim);
        // Подпись - справа от черты на 12, посередине высоты.
        assert!(pixels[100 * WIDTH + 120..100 * WIDTH + 200].contains(&Theme::DARK.raised));
    }

    #[test]
    fn two_panes_share_the_editor_room_across_a_gap() {
        // Место под редактор 722, за вычетом зазора 716: левой - доля 0.5.
        let halves = |right| Some(PaneSplit { share: 0.5, right });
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
        // Граница панели файлов - у левого острова, какая бы панель ни была активной.
        assert_eq!(panel_gap(&left), Some((266, 6)));
        assert_eq!(panel_gap(&right), Some((266, 6)));
        assert_eq!(
            pane_gap(&layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, None)),
            None
        );
        assert_eq!(
            panel_gap(&layout(1000, 562, 1.0, 260.0, false, 1, 0.0, 0.0, None)),
            Some((266, 6))
        );
        assert_eq!(
            panel_gap(&layout(
                1000,
                562,
                1.0,
                0.0,
                true,
                1,
                0.0,
                0.0,
                halves(true)
            )),
            None
        );
    }
}
