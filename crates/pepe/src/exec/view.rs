//! Типы видов исполнителя и видов, которые публикуют многие компоненты: области, места, вопросы о
//! файлах.

use std::{path::PathBuf, time::Instant};

use pepe_lib::updates::app_version::AppVersion;
use pepe_ui::text::UiText;

use super::{
    ComponentId, ViewReader,
    input::{Action, Context, HitSpot, KeyAction, Mods, TooltipContent},
    published::{AnyPublisher, ExecPublisher, HasPublisher, ViewType},
};
pub use crate::registry::AreaId;
use crate::widget::scroll::MoveAnimation;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    pub fn contains(&self, at: Point) -> bool {
        (self.x..self.x + self.width).contains(&at.x)
            && (self.y..self.y + self.height).contains(&at.y)
    }

    /// Прямоугольник в целых пикселях для списка рисования. Половина пикселя округляется вверх, как
    /// у рядов текста: их сдвиг округлён вниз, и окошко у строки движется вместе с ней.
    pub fn area(&self) -> pepe_ui::draw::PixelRect {
        let to_pixels = |coordinate: f64| (coordinate - 0.5).ceil().max(0.0) as usize;

        pepe_ui::draw::PixelRect {
            left: to_pixels(self.x),
            top: to_pixels(self.y),
            width: to_pixels(self.width),
            height: to_pixels(self.height),
        }
    }

    /// Прямоугольник `width` на `height` посередине этого.
    pub fn middle(&self, width: f64, height: f64) -> Rect {
        let (x, y) = ((self.width - width) / 2.0, (self.height - height) / 2.0);

        Rect::new(self.x + x, self.y + y, width, height)
    }
}

impl From<pepe_ui::draw::PixelRect> for Rect {
    fn from(rect: pepe_ui::draw::PixelRect) -> Self {
        let [x, y, width, height] =
            [rect.left, rect.top, rect.width, rect.height].map(|side| side as f64);

        Rect::new(x, y, width, height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AreaKey {
    pub component: ComponentId,
    pub area: AreaId,
}

impl AreaKey {
    pub fn new(component: ComponentId, area: AreaId) -> Self {
        AreaKey { component, area }
    }
}

impl HasPublisher for AreaKey {
    fn publisher(&self) -> ComponentId {
        self.component
    }
}

/// Корень дерева областей: окно.
pub const ROOT: AreaKey = AreaKey {
    component: ComponentId::Layout,
    area: AreaId::Root,
};

/// Наименьший по порядку ключ: с него начинается перебор мест области.
pub(super) const MIN_AREA_KEY: AreaKey = AreaKey {
    component: ComponentId::ALL[0],
    area: AreaId::Root,
};

/// Область редактора: сюда фокус возвращается, если больше некуда.
pub const EDITOR: AreaKey = AreaKey {
    component: ComponentId::Panes,
    area: AreaId::Editor,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AreaKind {
    /// Фон окна. Нажатия берёт раньше строк ввода, но после затемнения и окошек; окошко, которое не
    /// пропускает нажатий, закрывает и его.
    WindowBackground,
    /// Граница окна. Лежит поверх всего и работает и при модальном окошке.
    ResizeBorder,
    Pane,
    /// Строка ввода; `closes_on_outside_click` - её закрывает нажатие левой кнопкой мимо неё и её
    /// детей.
    InputLine {
        closes_on_outside_click: bool,
        /// Лежит над затемнением и экраном настроек: так у окошка веток.
        above_backdrop: bool,
    },
    Overlay {
        closes_on_outside_click: bool,
        /// Нажатие мимо достаётся области под точкой.
        click_through: bool,
    },
    Floating,
    /// Плашка в углу окна: лежит над панелями и рамкой окна, но под затемнением, меню и окошками.
    Card,
    /// Углы панелей: рисуются поверх обычных областей и строк ввода, но под остальными.
    PaneCorners,
    /// Затемнение окна вместе с его фоном под меню и окошками. Указателя не берёт.
    Backdrop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyHandling {
    pub context: Context,
    pub accepts_text: bool,
    /// Получает `Input::UnhandledKey` о нажатиях, которых не берёт, кроме одних модификаторов.
    pub sees_unhandled: bool,
}

/// Каким действием и из какого места открыта область.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenCause {
    pub action: Action,
    pub spot: HitSpot,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AreaView {
    pub kind: AreaKind,
    pub cause: Option<OpenCause>,
    pub key_handling: Option<KeyHandling>,
    /// Область берёт фокус, когда появляется.
    pub takes_focus: bool,
    /// Ребёнок контейнера, у которого фокус.
    pub focused_child: Option<AreaKey>,
    /// Действия раскладки, которые область сейчас берёт.
    pub actions: &'static [KeyAction],
    /// Те из них, которые не повторяются, пока клавишу держат.
    pub no_repeat: &'static [KeyAction],
    /// Область получает все нажатия как `Input::Shortcut`, раскладка не действует. Под окошком
    /// вопроса нажатий не получает.
    pub captures_shortcuts: bool,
    /// Левое нажатие в область и её детей при открытом меню только закрывает меню: так у панели
    /// файлов.
    pub click_only_closes_menu: bool,
}

impl AreaView {
    /// Область `kind` без клавиш.
    pub fn without_keys(kind: AreaKind) -> Self {
        AreaView {
            kind,
            cause: None,
            key_handling: None,
            takes_focus: false,
            focused_child: None,
            actions: &[],
            no_repeat: &[],
            captures_shortcuts: false,
            click_only_closes_menu: false,
        }
    }
}

pub struct Area;

impl ViewType for Area {
    type Publisher = AnyPublisher;
    type Id = AreaKey;
    type Value = AreaView;
}

/// Анимация прокрутки текста, вместе с которым движется место, в пикселях.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveAnimationXY {
    pub x: Option<MoveAnimation>,
    pub y: Option<MoveAnimation>,
}

/// Чьё это место и какая область его дала. Она и есть родитель; корень, окошко поверх и подсказка
/// ставят себя сами.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaceId {
    pub area: AreaKey,
    pub parent: AreaKey,
}

impl PlaceId {
    /// Место, которое область дала себе сама.
    pub fn self_placed(area: AreaKey) -> Self {
        let parent = area.clone();

        PlaceId { area, parent }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaceView {
    pub rect: Rect,
    /// Место поверх остальных мест той же области.
    pub on_top: bool,
    pub animation: MoveAnimationXY,
    pub clamp: Option<ClampedPosition>,
}

/// Место, которое не выходит за края: его левый край стоял бы в `left`, но удержан в `within`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClampedPosition {
    pub left: f64,
    pub within: (f64, f64),
}

impl PlaceView {
    /// Прямоугольник в момент `now`, с учётом анимации.
    pub fn at(&self, now: Instant) -> Rect {
        let offset = |animation: Option<MoveAnimation>| {
            animation.map_or(0.0, |animation| animation.offset(now))
        };
        let offset_x = offset(self.animation.x);
        let x = match self.clamp {
            Some(ClampedPosition { left, within }) => (left + offset_x).clamp(within.0, within.1),
            None => self.rect.x + offset_x,
        };

        Rect {
            x,
            y: self.rect.y + offset(self.animation.y),
            ..self.rect
        }
    }
}

impl From<Rect> for PlaceView {
    fn from(rect: Rect) -> Self {
        PlaceView {
            rect,
            ..Self::default()
        }
    }
}

pub struct Place;

impl ViewType for Place {
    type Publisher = AnyPublisher;
    type Id = PlaceId;
    type Value = PlaceView;
}

impl HasPublisher for PlaceId {
    fn publisher(&self) -> ComponentId {
        self.parent.component
    }
}

/// Вопрос о файле: его владелец и путь.
pub type FileQuestionId = (ComponentId, PathBuf);

impl HasPublisher for FileQuestionId {
    fn publisher(&self) -> ComponentId {
        self.0
    }
}

/// Вопрос о файле, который ждёт решения пользователя.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileQuestionView {
    pub title: String,
    /// Имя файла: им начинается пояснение, и оно выделено фоном.
    pub name: String,
    pub text: String,
    pub options: Vec<String>,
    /// Вариант, выбранный при открытии.
    pub primary: usize,
    /// Вариант, который Esc выбирает.
    pub cancel: Option<usize>,
    /// Вопрос виден, пока в активной панели показан этот файл.
    pub shown: PathBuf,
}

pub struct FileQuestion;

impl ViewType for FileQuestion {
    type Publisher = AnyPublisher;
    type Id = FileQuestionId;
    type Value = FileQuestionView;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowView {
    pub width: f64,
    pub height: f64,
    /// Масштаб экрана, который сообщила система.
    pub scale: f64,
    pub maximized: bool,
    pub focused: bool,
}

pub struct Window;

impl ViewType for Window {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = WindowView;
}

/// Область и место в ней: под указателем и захватившие его.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerTargetView {
    pub hovered: Option<(AreaKey, HitSpot)>,
    pub captured: Option<(AreaKey, HitSpot)>,
}

pub struct PointerTarget;

impl ViewType for PointerTarget {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = PointerTargetView;
}

/// Показанная подсказка; `None` - её нет.
pub type TooltipView = Option<TooltipContent>;

pub struct Tooltip;

impl ViewType for Tooltip {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = TooltipView;
}

pub struct HeldModifiers;

impl ViewType for HeldModifiers {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = Mods;
}

/// Корень проекта; пустой - окно без проекта (`ViewReader::project`).
pub struct Project;

impl ViewType for Project {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = PathBuf;
}

/// Версия запущенного редактора; не меняется.
pub struct RunningVersion;

impl ViewType for RunningVersion {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = AppVersion;
}

/// Идущая работа: компонент, который её начал, и её номер. Номера работ общие с номерами запросов
/// исполнителю, поэтому не повторяются.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkId {
    pub component: ComponentId,
    pub number: u64,
}

/// Как строка состояния рисует ход работы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkLook {
    /// Кольцо; пока доля неизвестна, оно вращается.
    Ring,
    /// Значок загрузки, полоса и проценты.
    Download,
}

/// Важность работы, по убыванию: из идущих показана самая важная.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkRank {
    /// Без неё не работают умные функции: сервер впервые читает проект.
    Preparing,
    /// Её попросил и ждёт пользователь.
    Requested,
    /// Идёт сама и ничему не мешает.
    Background,
}

/// Идущая работа для строки состояния. Подпись, вид и важность даёт тот, кто её публикует.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkView {
    pub id: WorkId,
    pub label: UiText,
    pub look: WorkLook,
    pub rank: WorkRank,
    pub since: Instant,
    /// Выполненная доля в процентах, если она известна.
    pub percent: Option<u64>,
    /// Можно ли остановить работу: тогда у её хода под указателем есть крестик.
    pub can_stop: bool,
}

/// Запросы в очереди работ, которые просили показать (`Query::shown`), по порядку начала.
pub struct QueryWorks;

impl ViewType for QueryWorks {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = Vec<WorkView>;
}

/// Работы, за которыми компонент следит сам: чужие процессы, запись git.
pub struct Works;

impl ViewType for Works {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = Vec<WorkView>;
}

/// Идёт ли запрос компонента `component`, показанный с подписью `label`.
pub fn is_query_shown(views: &ViewReader, component: ComponentId, label: UiText) -> bool {
    let works = views.read::<QueryWorks>(&()).into_iter().flatten();

    (works.into_iter()).any(|work| work.id.component == component && work.label == label)
}

impl HasPublisher for ComponentId {
    fn publisher(&self) -> ComponentId {
        *self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackView {
    /// Видимые области сверху вниз.
    pub order: Vec<AreaKey>,
    /// Выбранный ребёнок корня.
    pub focused_root_child: AreaKey,
    /// Область с фокусом: до неё доходят от выбранного ребёнка корня по `focused_child`.
    pub focused_area: AreaKey,
    /// Куда вернётся фокус, если его взял нынешний выбранный ребёнок корня.
    pub focus_return: Option<AreaKey>,
}

impl StackView {
    /// Ребёнок корня с фокусом, если не считать строки ввода, которая его взяла.
    pub fn focus_without_input(&self) -> &AreaKey {
        self.focus_return
            .as_ref()
            .unwrap_or(&self.focused_root_child)
    }
}

pub struct Stack;

impl ViewType for Stack {
    type Publisher = ExecPublisher;
    type Id = ();
    type Value = StackView;
}

#[cfg(test)]
mod tests {
    use super::Rect;

    /// Половина точки - вверх и влево, как сдвиг рядов текста.
    #[test]
    fn half_point_goes_up() {
        let rect = Rect::new(2.5, 10.5, 4.5, 2.0).area();
        assert_eq!(
            (rect.left, rect.top, rect.width, rect.height),
            (2, 10, 4, 2)
        );
    }
}
