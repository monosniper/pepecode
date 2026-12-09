//! Карта попаданий кадра: каждый нажимаемый и наводимый элемент при отрисовке оставляет в ней
//! своё место, слой, что он такое (`Target`), его роль, отключён ли он и подсказку. Вид
//! указателя и подсветка выводятся из роли одной таблицей (`look`). Наведение, нажатие, вид
//! указателя, подсветка и подсказка берутся только из карты прошлого кадра.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use winit::window::{CursorIcon, ResizeDirection};

use super::{Area, Canvas};
use crate::paint::{
    Button, HeadSpot, Layout, ModalSpot, Painter, PopupSpot, Rect, chrome::form,
    editor::layout::SPACE,
};

/// Ширина полосы у края окна, за которую меняют его размер.
const EDGE: f32 = 5.0;

/// Элемент карты попаданий кадра: что под указателем подсвечено и что сработает при нажатии.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Target {
    #[default]
    Nothing,
    /// Часть окна целиком.
    Zone(Zone),
    /// Сегмент или кнопка шапки панели файлов.
    Head(HeadSpot),
    /// Строка дерева или списка панели, номер в дереве или списке.
    Row(usize),
    /// Вкладка; `true` - указатель на её знаке закрытия.
    Tab(usize, bool),
    /// Кнопка настроек внизу панели.
    Footer,
    /// Сообщение строки статуса, которое нажимается.
    Notice,
    /// Кнопка "Файлы" на полоске спрятанной панели.
    Rail,
    /// Значок приложения на пустом редакторе: под указателем цветной, не нажимается.
    Logo,
    /// Место стартового экрана.
    Welcome(WelcomeSpot),
    /// Пункт пустого редактора проекта.
    Empty(EmptyItem),
    /// Место модального окошка.
    Modal(ModalSpot),
    /// Строка списка поиска по проекту.
    Line(usize),
    /// Кнопка окошка поиска по файлу.
    Find(FindButton),
    /// Кнопка распаковки во вкладке архива.
    Unpack,
    /// Кнопка масштаба картинки.
    Zoom(ZoomButton),
    /// Кнопка полосы над просмотром.
    Bar(BarButton),
    /// Кнопка проигрывания видео.
    Play,
    /// Миниатюра страницы PDF.
    Thumb(usize),
    /// Знак реализаций или перехода к методу интерфейса у строки файла с этим номером.
    Sign(usize),
    /// Знак свёртки у строки файла с этим номером.
    Fold(usize),
    /// Плашка свёрнутого у строки файла с этим номером.
    Plate(usize),
    /// Знак докблока с первой строкой с этим номером и сам оформленный докблок: щелчок
    /// переключает его вид.
    Doc(usize),
    /// Место во всплывающем списке.
    Popup(PopupSpot),
    /// Место на экране настроек.
    Form(form::Spot),
    /// Кнопка заголовка окна.
    Title(Button),
    /// Текст предпросмотра окошка поиска по проекту.
    Peek,
    /// Карточка подсказки о слове.
    Info,
    /// Текст редактора с клавишами: текст, колонка номеров и знаков.
    Text,
    /// Полоса прокрутки редактора.
    Scrollbar,
    /// Отметка замечаний у строки с этим номером на полосе прокрутки.
    Mark(usize),
    /// Картинка во вкладке: её тянут.
    Picture,
    /// Ссылка описания подсказки о слове или оформленного докблока: номер в ссылках кадра
    /// (`Painter::link`).
    Link(usize),
    /// Поле ввода: на экране настроек - номер его строки, в остальных местах поле одно, 0.
    Field(usize),
}

/// Место стартового экрана.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WelcomeSpot {
    /// Кнопка "Открыть папку".
    Open,
    /// Недавний проект с этим номером в списке.
    Recent(usize),
    /// Крестик "Убрать из недавних" у недавнего проекта с этим номером.
    Forget(usize),
}

/// Пункт пустого редактора проекта: действие его сочетания.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyItem {
    /// Найти файл.
    File,
    /// Поиск по проекту.
    Grep,
}

/// Кнопка окошка поиска по файлу.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FindButton {
    /// К предыдущему найденному.
    Previous,
    /// К следующему найденному.
    Next,
    Close,
}

/// Кнопка масштаба картинки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomButton {
    /// Мельче.
    Out,
    /// Вписать или 100%.
    Toggle,
    /// Крупнее.
    In,
    /// Вписать.
    Fit,
}

/// Кнопка полосы над просмотром.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarButton {
    /// Открыть во внешнем плеере.
    Player,
}

/// Слой элемента: верхний слой закрывает нижние, в слое - нарисованный позже.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Layer {
    /// Части окна и всё, что лежит в них вровень.
    #[default]
    Base,
    /// Окошки и подсказки поверх редактора.
    Over,
    /// Окошки посреди редактора, закрывающие его.
    Modal,
    /// Всплывающие списки и окошки поверх всего окна.
    Popup,
    /// Края окна, за которые меняют его размер.
    Edge,
}

/// Часть окна: от неё зависят колесо, правая кнопка и жесты.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    /// Предпросмотр справа от редактора.
    Aside,
    /// Граница между текстом и предпросмотром, за которую её тянут.
    AsideGrip,
    /// Правая граница колонки авторов строк.
    BlameGrip,
    /// Край окна, за который меняют его размер.
    Edge(ResizeDirection),
    /// Заголовок окна.
    Title,
    Panel,
    /// Полоска спрятанной панели файлов.
    Rail,
    /// Граница панели файлов, за которую её тянут.
    Grip,
    /// Зазор между двумя панелями редактора, за который их делят.
    PaneGrip,
    /// Остров панели редактора, которая не принимает клавиши.
    Other,
    Tabs,
    /// Полоса над просмотром файла не с текстом.
    Bar,
    /// Редактор: текст, картинка, PDF, архив или стартовый; модалка настроек с затемнением.
    Pane,
    /// Строка статуса.
    Status,
    /// Поверхность окошка или списка: под ней ничего не наводится и не нажимается.
    Float,
}

/// Роль элемента в карте: из неё выводятся вид указателя и подсветка под указателем.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Role {
    /// Откликается на наведение (меняет вид), но не нажимается: обычная стрелка.
    Glance,
    /// Поверхность окошка, часть окна или область без своего действия: закрывает лежащее под
    /// ней.
    Area,
    Button,
    /// Переключатель: флажок, сегмент, карточка выбора, переключатель вида.
    Toggle,
    /// Строка списка, дерева, меню, раздела; миниатюра страницы.
    Item,
    /// Вкладка: выбирается щелчком и тянется.
    Tab,
    Link,
    /// Поле ввода.
    Input,
    /// Текст, в котором ставят курсор и выделяют: редактор, предпросмотр поиска по проекту.
    Text,
    /// Граница между частями окна, которую тянут вбок.
    Splitter,
    /// Край окна, за который меняют его размер.
    Edge(ResizeDirection),
    /// Перетаскиваемое: картинка, шапка модалки.
    Drag,
    /// Полоса прокрутки.
    Scrollbar,
    /// Отметка замечания у полосы прокрутки.
    Marker,
}

/// Вид указателя над элементом роли `role` и подсвечивается ли элемент под указателем.
/// Отключённый (`disabled`) - стрелка без подсветки.
pub(crate) fn look(role: Role, disabled: bool) -> (CursorIcon, bool) {
    if disabled {
        return (CursorIcon::Default, false);
    }
    match role {
        Role::Area => (CursorIcon::Default, false),
        Role::Glance => (CursorIcon::Default, true),
        Role::Button
        | Role::Toggle
        | Role::Item
        | Role::Tab
        | Role::Link
        | Role::Scrollbar
        | Role::Marker => (CursorIcon::Pointer, true),
        Role::Input => (CursorIcon::Text, true),
        Role::Text => (CursorIcon::Text, false),
        Role::Splitter => (CursorIcon::EwResize, false),
        Role::Edge(direction) => (CursorIcon::from(direction), false),
        Role::Drag => (CursorIcon::Grab, false),
    }
}

/// Место в карте.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Прямоугольник в пикселях окна.
    pub rect: Rect,
    pub(crate) layer: Layer,
    pub(crate) target: Target,
    pub(crate) role: Role,
    /// Отключённый элемент закрывает лежащее под ним, но не нажимается и не подсвечивается.
    pub(crate) disabled: bool,
    /// Подсказка, всплывающая над элементом.
    pub(crate) tip: Option<Tip>,
}

impl Hit {
    pub(crate) fn icon(&self) -> CursorIcon {
        look(self.role, self.disabled).0
    }

    /// Подсвечивается ли элемент под указателем.
    pub(crate) fn lit(&self) -> bool {
        look(self.role, self.disabled).1
    }
}

/// Подсказка элемента.
#[derive(Clone, Debug, PartialEq)]
pub enum Tip {
    /// Замечание карточкой `info`: текст и ошибка ли это (текст красный).
    Problem { text: Arc<str>, error: bool },
    /// Кнопка: название и клавиша плашкой справа от неё (`Painter::button_tip`).
    Button {
        name: &'static str,
        key: &'static str,
    },
    /// Строка плашкой под элементом (`Painter::button_tip`) после `TEXT_DELAY` неподвижного
    /// наведения.
    Text(Arc<str>),
}

/// Сколько указатель стоит на элементе, пока не покажется его подсказка `Tip::Text`.
const TEXT_DELAY: Duration = Duration::from_millis(500);

impl Tip {
    /// Сколько указатель стоит на элементе до показа подсказки.
    fn delay(&self) -> Duration {
        match self {
            Tip::Text(_) => TEXT_DELAY,
            Tip::Problem { .. } | Tip::Button { .. } => Duration::ZERO,
        }
    }
}

/// Ожидание подсказки: элемент под указателем и когда покажется его подсказка, когда подсказка
/// была показана последний раз.
#[derive(Default)]
pub(crate) struct TipWait {
    over: Option<(Target, Instant)>,
    shown: Option<Instant>,
}

impl TipWait {
    /// Когда показать подсказку `tip` элемента `target` под указателем, если сейчас `now`:
    /// не позже `now` - уже показывать. Подсказка соседнего элемента, пока не вышла задержка
    /// от показа прошлой, показывается сразу. Без подсказки - `None`.
    pub(crate) fn due(&mut self, under: Option<(Target, &Tip)>, now: Instant) -> Option<Instant> {
        let Some((target, tip)) = under else {
            self.over = None;
            return None;
        };
        let warm = (self.shown).is_some_and(|at| now.saturating_duration_since(at) < tip.delay());
        let at = match self.over {
            Some((over, at)) if over == target => at,
            _ if warm => now,
            _ => now + tip.delay(),
        };
        self.over = Some((target, at));
        if at <= now {
            self.shown = Some(now);
        }

        Some(at)
    }
}

/// Что под указателем: нажимаемый элемент (`Target::Nothing` над частью окна, отключённым и
/// пустым местом), подсвечивается ли он, вид указателя и подсказка.
#[derive(Debug, PartialEq)]
pub struct Aim {
    pub hot: Target,
    pub lit: bool,
    pub icon: CursorIcon,
    pub tip: Option<Tip>,
}

/// Карта кадра: места в порядке отрисовки.
#[derive(Default)]
pub struct Hits {
    hits: Vec<Hit>,
}

impl Hits {
    pub(crate) fn add(&mut self, hit: Hit) {
        self.hits.push(hit);
    }

    /// Места под точкой окна `point` сверху вниз.
    pub(crate) fn under(&self, point: (f64, f64)) -> Vec<&Hit> {
        let mut found: Vec<(usize, &Hit)> = (self.hits.iter().enumerate())
            .filter(|(_, hit)| hit.rect.contains(point))
            .collect();
        found.sort_by_key(|&(index, hit)| std::cmp::Reverse((hit.layer, index)));

        found.into_iter().map(|(_, hit)| hit).collect()
    }

    /// Верхнее место под точкой окна `point`.
    pub(crate) fn at(&self, point: (f64, f64)) -> Option<&Hit> {
        self.under(point).into_iter().next()
    }

    /// Что под точкой окна `point` для указателя по верхнему месту.
    pub fn aim(&self, point: (f64, f64)) -> Aim {
        let hit = self.at(point);
        let (icon, lit) = hit.map_or((CursorIcon::Default, false), |hit| (hit.icon(), hit.lit()));
        // Отключённое закрывает лежащее под ним, но не нажимается.
        let hot = match hit {
            Some(hit) if !hit.disabled && !matches!(hit.target, Target::Zone(_)) => hit.target,
            _ => Target::Nothing,
        };
        let tip = hit.and_then(|hit| hit.tip.clone());

        Aim {
            hot,
            lit,
            icon,
            tip,
        }
    }

    /// Место элемента `target`; у повторённого - нарисованное последним.
    pub fn find(&self, target: Target) -> Option<&Hit> {
        self.hits.iter().rev().find(|hit| hit.target == target)
    }

    /// Часть окна под точкой: верхняя из частей, если над ней нет поверхности окошка.
    pub fn zone(&self, point: (f64, f64)) -> Option<Zone> {
        self.under(point)
            .into_iter()
            .find_map(|hit| match hit.target {
                Target::Zone(zone) => Some(zone),
                _ => None,
            })
    }
}

impl Painter {
    /// Оставляет в карте кадра элемент `target` роли `role` на месте `rect` холста `canvas`, в
    /// его слое: видимая в холсте часть, в пикселях окна. При отрисовке другой панели элементы
    /// не оставляются: она вся - одно место.
    pub(in crate::paint) fn hit(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        target: Target,
        role: Role,
    ) {
        self.put(canvas, rect, (target, role, false), None);
    }

    /// То же для элемента, отключённого при `disabled`.
    pub(in crate::paint) fn hit_off(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        target: Target,
        role: Role,
        disabled: bool,
    ) {
        self.put(canvas, rect, (target, role, disabled), None);
    }

    /// То же с подсказкой `tip`.
    pub(in crate::paint) fn hit_tip(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        target: Target,
        role: Role,
        tip: Tip,
    ) {
        self.put(canvas, rect, (target, role, false), Some(tip));
    }

    /// Подсказка `tip` к последнему оставленному в карте элементу, если это `target`.
    pub(in crate::paint) fn tip(&mut self, target: Target, tip: Tip) {
        if let Some(hit) = self.hits.hits.last_mut().filter(|hit| hit.target == target) {
            hit.tip = Some(tip);
        }
    }

    fn put(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        (target, role, disabled): (Target, Role, bool),
        tip: Option<Tip>,
    ) {
        if self.mute {
            return;
        }
        let area = canvas.area;
        let left = rect.left.max(0.0);
        let right = rect.right().min(area.width as f32);
        let top = rect.top.max(0);
        let bottom = (rect.top + rect.height as i32).min(area.height as i32);
        if right <= left || bottom <= top {
            return;
        }
        let rect = Rect {
            left: area.left as f32 + left,
            top: area.top as i32 + top,
            width: right - left,
            height: (bottom - top) as usize,
        };
        let layer = canvas.layer;
        self.hits.add(Hit {
            rect,
            layer,
            target,
            role,
            disabled,
            tip,
        });
    }

    /// Поверхность окошка или списка на месте `rect`: под ней ничего не наводится.
    pub(in crate::paint) fn surface(&mut self, canvas: &Canvas, rect: Rect) {
        self.hit(canvas, rect, Target::Zone(Zone::Float), Role::Area);
    }

    /// Весь холст `canvas` - часть окна `zone` роли `role`.
    pub(crate) fn zone(&mut self, canvas: &Canvas, zone: Zone, role: Role) {
        let rect = canvas.whole();
        self.hit(canvas, rect, Target::Zone(zone), role);
    }

    /// Части окна раскладки `layout` (`other` - раскладка другой панели) в карте кадра; края
    /// окна - только у неразвёрнутого (`maximized`) окна.
    pub fn regions(&mut self, canvas: &mut Canvas, scale: f32, layout: &Layout, maximized: bool) {
        let space = SPACE * scale;
        let area = |area: Area| Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        let (title, status, panel) = (layout.title, layout.status, layout.panel);
        let middle = Rect {
            left: 0.0,
            top: title.height as i32,
            width: canvas.area.width as f32,
            height: status.top.saturating_sub(title.height),
        };
        let mut zones = vec![
            (area(layout.own), Zone::Pane),
            (area(layout.tabs), Zone::Tabs),
        ];
        if layout.bar.height > 0 {
            zones.push((area(layout.bar), Zone::Bar));
        }
        let pane_right = (layout.pane.left + layout.pane.width) as f32;
        if layout.preview.width > 0 {
            zones.push((area(layout.preview), Zone::Aside));
            let grip = match layout.island {
                true => {
                    let from = (layout.sheet.left + layout.sheet.width) as f32;
                    (from, layout.preview.left as f32 - from)
                }
                false => (pane_right - space / 2.0, space),
            };
            let rect = Rect {
                left: grip.0,
                width: grip.1,
                ..middle
            };
            zones.push((rect, Zone::AsideGrip));
        }
        if layout.blame.width > 0 {
            let rect = Rect {
                left: (layout.blame.left + layout.blame.width) as f32 - space / 2.0,
                width: space,
                ..area(layout.blame)
            };
            zones.push((rect, Zone::BlameGrip));
        }
        let panel_right = (panel.left + panel.width) as f32;
        zones.push((
            Rect {
                width: panel_right,
                ..middle
            },
            Zone::Panel,
        ));
        if layout.rail.width > 0 {
            zones.push((area(layout.rail), Zone::Rail));
        }
        if let Some((from, gap)) = crate::paint::panel_gap(layout) {
            let rect = Rect {
                left: from as f32,
                width: gap as f32,
                ..middle
            };
            zones.push((rect, Zone::Grip));
        }
        if layout.other.width > 0 {
            zones.push((area(layout.other), Zone::Other));
        }
        if let Some((from, gap)) = crate::paint::pane_gap(layout) {
            let rect = Rect {
                left: from as f32,
                width: gap as f32,
                ..middle
            };
            zones.push((rect, Zone::PaneGrip));
        }
        zones.push((area(title), Zone::Title));
        zones.push((area(status), Zone::Status));
        for (rect, zone) in zones {
            let role = match zone {
                Zone::Grip | Zone::PaneGrip | Zone::AsideGrip | Zone::BlameGrip => Role::Splitter,
                _ => Role::Area,
            };
            self.hit(canvas, rect, Target::Zone(zone), role);
        }
        if maximized {
            return;
        }
        let edges = canvas.above(Layer::Edge);
        let (width, height) = (edges.area.width as f32, edges.area.height);
        let band = EDGE * scale;
        let (thick, tall) = (band.ceil() as usize, height as i32 - band.ceil() as i32);
        let side = |left, top, width, height| Rect {
            left,
            top,
            width,
            height,
        };
        use ResizeDirection::*;
        for (rect, direction) in [
            (side(0.0, 0, width, thick), North),
            (side(0.0, tall, width, thick), South),
            (side(0.0, 0, band, height), West),
            (side(width - band, 0, band, height), East),
            (side(0.0, 0, band, thick), NorthWest),
            (side(width - band, 0, band, thick), NorthEast),
            (side(0.0, tall, band, thick), SouthWest),
            (side(width - band, tall, band, thick), SouthEast),
        ] {
            let target = Target::Zone(Zone::Edge(direction));
            self.hit(&edges, rect, target, Role::Edge(direction));
        }
    }

    /// Карта нарисованного кадра.
    pub fn hits(&self) -> &Hits {
        &self.hits
    }

    /// Новый кадр: карта собирается заново.
    pub fn begin(&mut self) {
        self.hits.hits.clear();
        self.fields.clear();
        self.links.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Area;

    fn rect(left: f32, top: i32, width: f32, height: usize) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    #[test]
    fn upper_layer_covers_lower_and_later_covers_earlier() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 100 * 100];
        let area = Area {
            left: 10,
            top: 20,
            width: 50,
            height: 50,
        };
        let mut canvas = Canvas::new(&mut pixels, 100, area);
        painter.zone(&canvas, Zone::Pane, Role::Text);
        let popup = canvas.above(Layer::Popup);
        painter.hit(&popup, rect(0.0, 0, 20.0, 20), Target::Row(1), Role::Item);
        painter.hit(&canvas, rect(0.0, 0, 30.0, 30), Target::Row(2), Role::Item);
        painter.hit(&canvas, rect(5.0, 5, 30.0, 30), Target::Row(3), Role::Item);
        let hits = painter.hits();
        // В пикселях окна: холст начинается с (10, 20).
        assert_eq!(
            hits.at((12.0, 22.0)).map(|hit| &hit.target),
            Some(&Target::Row(1))
        );
        assert_eq!(
            hits.at((36.0, 46.0)).map(|hit| &hit.target),
            Some(&Target::Row(3))
        );
        assert_eq!(
            hits.at((12.0, 48.0)).map(|hit| &hit.target),
            Some(&Target::Row(2))
        );
        let at = hits.at((50.0, 60.0)).expect("область холста");
        assert_eq!(
            (at.target, at.icon()),
            (Target::Zone(Zone::Pane), CursorIcon::Text)
        );
        assert!(hits.at((5.0, 5.0)).is_none());
        assert_eq!(hits.zone((12.0, 22.0)), Some(Zone::Pane));
    }

    #[test]
    fn places_are_cut_by_their_canvas_and_a_card_hides_what_is_under_it() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 100 * 100];
        let area = Area {
            left: 0,
            top: 0,
            width: 40,
            height: 40,
        };
        let mut canvas = Canvas::new(&mut pixels, 100, area);
        painter.zone(&canvas, Zone::Panel, Role::Area);
        painter.hit(&canvas, rect(30.0, 0, 30.0, 10), Target::Row(0), Role::Item);
        let over = canvas.above(Layer::Over);
        painter.surface(&over, rect(0.0, 20, 40.0, 20));
        let hits = painter.hits();
        assert_eq!(
            hits.at((35.0, 5.0)).map(|hit| &hit.target),
            Some(&Target::Row(0))
        );
        assert_eq!(hits.at((45.0, 5.0)), None);
        // Над поверхностью окошка: ни строки панели, ни самой панели.
        let top = hits.at((5.0, 30.0)).expect("поверхность");
        assert_eq!(top.target, Target::Zone(Zone::Float));
        assert_eq!(hits.zone((5.0, 30.0)), Some(Zone::Float));
    }

    #[test]
    fn the_role_alone_gives_the_pointer_and_the_hover() {
        use CursorIcon::*;
        let table = [
            (Role::Area, Default, false),
            (Role::Button, Pointer, true),
            (Role::Toggle, Pointer, true),
            (Role::Item, Pointer, true),
            (Role::Tab, Pointer, true),
            (Role::Link, Pointer, true),
            (Role::Scrollbar, Pointer, true),
            (Role::Marker, Pointer, true),
            (Role::Input, Text, true),
            (Role::Text, Text, false),
            (Role::Splitter, EwResize, false),
            (Role::Edge(ResizeDirection::SouthEast), SeResize, false),
            (Role::Drag, Grab, false),
        ];
        for (role, icon, lit) in table {
            assert_eq!(look(role, false), (icon, lit), "{role:?}");
            assert_eq!(look(role, true), (Default, false), "{role:?}");
        }
    }

    #[test]
    fn a_disabled_element_covers_what_is_under_it_but_is_not_hot() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 40 * 40];
        let area = Area {
            left: 0,
            top: 0,
            width: 40,
            height: 40,
        };
        let canvas = Canvas::new(&mut pixels, 40, area);
        painter.zone(&canvas, Zone::Title, Role::Area);
        painter.hit(&canvas, rect(0.0, 0, 40.0, 20), Target::Row(0), Role::Item);
        let button = Target::Title(crate::paint::Button::Branch);
        painter.hit_off(&canvas, rect(0.0, 0, 20.0, 20), button, Role::Button, true);
        painter.hit_off(
            &canvas,
            rect(20.0, 0, 20.0, 20),
            Target::Footer,
            Role::Button,
            false,
        );
        let hits = painter.hits();
        let aim = hits.aim((5.0, 5.0));
        assert_eq!(
            (aim.hot, aim.lit, aim.icon),
            (Target::Nothing, false, CursorIcon::Default)
        );
        assert_eq!(hits.zone((5.0, 5.0)), Some(Zone::Title));
        let aim = hits.aim((25.0, 5.0));
        assert_eq!(
            (aim.hot, aim.lit, aim.icon),
            (Target::Footer, true, CursorIcon::Pointer)
        );
    }

    #[test]
    fn what_is_not_registered_does_not_catch_the_pointer() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 40 * 40];
        let area = Area {
            left: 0,
            top: 0,
            width: 40,
            height: 40,
        };
        let mut canvas = Canvas::new(&mut pixels, 40, area);
        painter.zone(&canvas, Zone::Pane, Role::Text);
        painter.hit(&canvas, rect(0.0, 0, 40.0, 20), Target::Text, Role::Text);
        // Окошко: поверхность и кнопка; подпись в нём не регистрируется.
        let over = canvas.above(Layer::Over);
        painter.surface(&over, rect(0.0, 20, 40.0, 20));
        painter.hit(
            &over,
            rect(30.0, 30, 10.0, 10),
            Target::Footer,
            Role::Button,
        );
        let hits = painter.hits();
        let label = hits.aim((5.0, 25.0));
        assert_eq!(
            (label.hot, label.lit, label.icon),
            (Target::Nothing, false, CursorIcon::Default)
        );
        // Текст нажимается, но не подсвечивается.
        let text = hits.aim((5.0, 5.0));
        assert_eq!(
            (text.hot, text.lit, text.icon),
            (Target::Text, false, CursorIcon::Text)
        );
        assert_eq!(hits.aim((35.0, 35.0)).hot, Target::Footer);
    }

    #[test]
    fn muted_painting_leaves_nothing() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 10 * 10];
        let area = Area {
            left: 0,
            top: 0,
            width: 10,
            height: 10,
        };
        let canvas = Canvas::new(&mut pixels, 10, area);
        painter.mute = true;
        painter.hit(&canvas, rect(0.0, 0, 5.0, 5), Target::Row(0), Role::Item);
        painter.mute = false;
        assert!(painter.hits().at((1.0, 1.0)).is_none());
        painter.hit(&canvas, rect(0.0, 0, 5.0, 5), Target::Row(0), Role::Item);
        assert!(painter.hits().find(Target::Row(0)).is_some());
        painter.begin();
        assert!(painter.hits().find(Target::Row(0)).is_none());
    }

    #[test]
    fn regions_cover_the_window_and_edges_lie_on_top_of_everything() {
        let (width, height) = (1000, 562);
        let layout = crate::paint::layout(width, height, 1.0, 260.0, false, 1, 0.0, 0.5, None);
        let mut pixels = vec![0; width * height];
        let mut painter = Painter::new();
        let mut paint = |painter: &mut Painter, maximized| {
            painter.begin();
            let mut canvas = crate::paint::tests::whole(&mut pixels, width);
            painter.regions(&mut canvas, 1.0, &layout, maximized);
        };
        paint(&mut painter, false);
        let zone = |painter: &Painter, x, y| painter.hits().zone((x, y));
        let icon = |painter: &Painter, x, y| painter.hits().at((x, y)).map(|hit| hit.icon());
        let middle = (layout.pane.top + layout.pane.height / 2) as f64;
        let (pane, panel) = (layout.pane, layout.panel);
        assert_eq!(zone(&painter, 500.0, 15.0), Some(Zone::Title));
        assert_eq!(zone(&painter, 100.0, middle), Some(Zone::Panel));
        let grip = (panel.left + panel.width) as f64 + 3.0;
        assert_eq!(zone(&painter, grip, middle), Some(Zone::Grip));
        assert_eq!(icon(&painter, grip, middle), Some(CursorIcon::EwResize));
        let tabs = (layout.tabs.top + 5) as f64;
        assert_eq!(
            zone(&painter, (pane.left + 20) as f64, tabs),
            Some(Zone::Tabs)
        );
        assert_eq!(
            zone(&painter, (pane.left + 20) as f64, middle),
            Some(Zone::Pane)
        );
        let aside = (layout.preview.left + 20) as f64;
        assert_eq!(zone(&painter, aside, middle), Some(Zone::Aside));
        let border = (pane.left + pane.width) as f64;
        assert_eq!(zone(&painter, border, middle), Some(Zone::AsideGrip));
        assert_eq!(
            zone(&painter, 500.0, (height - 10) as f64),
            Some(Zone::Status)
        );
        // Края окна - поверх всего; у развёрнутого окна их нет.
        let corner = Some(Zone::Edge(ResizeDirection::NorthWest));
        assert_eq!(zone(&painter, 2.0, 2.0), corner);
        assert_eq!(
            painter.hits().at((2.0, 2.0)).map(|hit| hit.layer),
            Some(Layer::Edge)
        );
        let east = Some(Zone::Edge(ResizeDirection::East));
        assert_eq!(zone(&painter, (width - 2) as f64, middle), east);
        paint(&mut painter, true);
        assert_eq!(zone(&painter, 2.0, 2.0), Some(Zone::Title));
        // Спрятанная панель: у левого края - полоска, без границы, которую тянут.
        let layout = crate::paint::layout(width, height, 1.0, 0.0, true, 1, 0.0, 0.0, None);
        painter.begin();
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        painter.regions(&mut canvas, 1.0, &layout, true);
        assert_eq!(zone(&painter, 15.0, middle), Some(Zone::Rail));
        assert_eq!(zone(&painter, 33.0, middle), Some(Zone::Pane));
    }

    #[test]
    fn tip_goes_only_to_the_element_just_left() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 100 * 40];
        let canvas = crate::paint::tests::whole(&mut pixels, 100);
        let rect = Rect {
            left: 0.0,
            top: 0,
            width: 20.0,
            height: 20,
        };
        painter.begin();
        painter.hit(
            &canvas,
            rect,
            Target::Footer,
            crate::paint::kit::Role::Button,
        );
        let tip = Tip::Button {
            name: "a",
            key: "b",
        };
        painter.tip(Target::Rail, tip.clone());
        assert_eq!(painter.hits().aim((5.0, 5.0)).tip, None);
        painter.tip(Target::Footer, tip.clone());
        assert_eq!(painter.hits().aim((5.0, 5.0)).tip, Some(tip));
    }

    #[test]
    fn text_tip_waits_still_hover_and_passes_to_a_neighbour_at_once() {
        let mut wait = TipWait::default();
        let path = Tip::Text("src/a.rs".into());
        let (a, b) = (Target::Tab(0, false), Target::Tab(1, false));
        let start = Instant::now();
        let ms = |n| start + Duration::from_millis(n);
        assert_eq!(wait.due(Some((a, &path)), start), Some(ms(500)));
        assert_eq!(wait.due(Some((a, &path)), ms(300)), Some(ms(500)));
        assert_eq!(wait.due(Some((a, &path)), ms(500)), Some(ms(500)));
        // Показанная подсказка переходит на соседа без задержки.
        assert_eq!(wait.due(Some((b, &path)), ms(600)), Some(ms(600)));
        // Уход с элемента прячет сразу; вернувшийся позже задержки ждёт её заново.
        assert_eq!(wait.due(None, ms(700)), None);
        assert_eq!(wait.due(Some((a, &path)), ms(1300)), Some(ms(1800)));
        // Подсказка кнопки - сразу.
        let button = Tip::Button { name: "a", key: "" };
        assert_eq!(
            wait.due(Some((Target::Rail, &button)), ms(1400)),
            Some(ms(1400))
        );
    }
}
