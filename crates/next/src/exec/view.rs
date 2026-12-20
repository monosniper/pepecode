//! Ключи исполнителя и семейства многих публикующих: области, места, стоящие вопросы.

use std::{path::PathBuf, time::Instant};

use super::{
    Part,
    input::{Act, Context, K, Mods, Source, Tip as Told},
    key::{ByExec, Key, Many, Owned},
};
pub use crate::list::{AreaId, Sign};
use crate::widget::scroll::Glide;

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

    pub fn has(&self, at: Point) -> bool {
        (self.x..self.x + self.width).contains(&at.x)
            && (self.y..self.y + self.height).contains(&at.y)
    }

    /// Область списка рисования: целые точки. Половина точки - вверх, как у рядов текста: их сдвиг
    /// округлён вниз, и окошко у строки едет вместе с ней.
    pub fn area(&self) -> pepe_ui::draw::Area {
        let whole = |side: f64| (side - 0.5).ceil().max(0.0) as usize;

        pepe_ui::draw::Area {
            left: whole(self.x),
            top: whole(self.y),
            width: whole(self.width),
            height: whole(self.height),
        }
    }

    /// Прямоугольник `width` на `height` посередине этого.
    pub fn middle(&self, width: f64, height: f64) -> Rect {
        let (x, y) = ((self.width - width) / 2.0, (self.height - height) / 2.0);

        Rect::new(self.x + x, self.y + y, width, height)
    }
}

impl From<pepe_ui::draw::Area> for Rect {
    fn from(area: pepe_ui::draw::Area) -> Self {
        let [x, y, width, height] =
            [area.left, area.top, area.width, area.height].map(|side| side as f64);

        Rect::new(x, y, width, height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AreaRef {
    pub part: Part,
    pub area: AreaId,
}

impl AreaRef {
    pub fn new(part: Part, area: AreaId) -> Self {
        AreaRef { part, area }
    }
}

impl Owned for AreaRef {
    fn part(&self) -> Part {
        self.part
    }
}

/// Корень дерева областей: окно.
pub const ROOT: AreaRef = AreaRef {
    part: Part::Layout,
    area: AreaId::Root,
};

/// Наименьшая по порядку: с неё начинается перебор мест области.
pub(super) const FIRST: AreaRef = AreaRef {
    part: Part::ALL[0],
    area: AreaId::Root,
};

/// Область редактора: сюда клавиши возвращаются, когда некуда больше.
pub const EDITOR: AreaRef = AreaRef {
    part: Part::Panes,
    area: AreaId::Editor,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AreaKind {
    /// Рамка окна: нажимается поверх строк ввода, под затемнением и оверлеями; окошко, которое не
    /// пропускает нажатий, держит и её.
    Frame,
    /// Края окна: поверх всего, модальность их не держит.
    Rim,
    Pane,
    /// Строка ввода; `dismiss` - её закрывает нажатие левой кнопкой мимо неё и её детей.
    Line {
        dismiss: bool,
        /// Нажатие мимо клавиш у неё не отнимает: у main строки ссылки и сообщения.
        keeps: bool,
        /// Над затемнением и экраном настроек: у main окошко веток.
        high: bool,
    },
    Overlay {
        /// Нажатие мимо закрывает.
        dismiss: bool,
        /// Нажатие мимо идёт дальше.
        passes: bool,
    },
    Tip,
    /// Рисуется поверх обычных областей и строк ввода и под остальными: рама.
    Cover,
    /// Затемнение окна вместе с рамкой, под меню и окошками; указателя не берёт.
    Veil,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub context: Context,
    /// Принимает набор текста.
    pub text: bool,
    /// Видит нажатия, которых не берёт, кроме одних модификаторов (`Input::Passed`).
    pub passing: bool,
}

/// Каким действием и откуда открыта область.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub act: Act,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AreaView {
    pub kind: AreaKind,
    pub origin: Option<Origin>,
    pub keys: Option<Keys>,
    /// Появившись, область берёт клавиши.
    pub take: bool,
    /// Какой ребёнок контейнера принимает клавиши.
    pub active: Option<AreaRef>,
    /// Действия раскладки, которые область берёт сейчас.
    pub acts: &'static [K],
    /// Какие из них удержание клавиши не повторяет.
    pub once: &'static [K],
    /// Область берёт все нажатия сочетаниями (`Input::Stroke`), раскладка не работает; под
    /// окошком вопроса молчит.
    pub strokes: bool,
    /// Левое нажатие мимо открытого меню в область и её детей только закрывает меню: панель
    /// файлов у main.
    pub deaf_under_menu: bool,
}

impl AreaView {
    /// Область `kind` без клавиш.
    pub fn plain(kind: AreaKind) -> Self {
        AreaView {
            kind,
            origin: None,
            keys: None,
            take: false,
            active: None,
            acts: &[],
            once: &[],
            strokes: false,
            deaf_under_menu: false,
        }
    }
}

pub struct Area;

impl Key for Area {
    type Pub = Many;
    type Id = AreaRef;
    type Value = AreaView;
}

/// Доезд текста, с которым едет место, в точках.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slide {
    pub across: Option<Glide>,
    pub down: Option<Glide>,
}

/// Чьё место и какая область его дала: она и есть родитель; у корня, оверлея и подсказки - сама.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaceId {
    pub area: AreaRef,
    pub by: AreaRef,
}

impl PlaceId {
    /// Область ставит себя сама.
    pub fn own(area: AreaRef) -> Self {
        let by = area.clone();

        PlaceId { area, by }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlaceView {
    pub rect: Rect,
    /// Место поверх остальных мест той же области.
    pub over: bool,
    /// Едет вместе с текстом.
    pub slide: Slide,
    pub pinned: Option<Pinned>,
}

/// Место, которое держат края: без них его левый край был бы в `left`, с ними он не выходит из
/// `within`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinned {
    pub left: f64,
    pub within: (f64, f64),
}

impl PlaceView {
    /// Прямоугольник в `now`.
    pub fn at(&self, now: Instant) -> Rect {
        let left = |glide: Option<Glide>| glide.map_or(0.0, |glide| glide.left(now));
        let across = left(self.slide.across);
        let x = match self.pinned {
            Some(Pinned { left, within }) => (left + across).clamp(within.0, within.1),
            None => self.rect.x + across,
        };

        Rect {
            x,
            y: self.rect.y + left(self.slide.down),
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

/// Место области.
pub struct Place;

impl Key for Place {
    type Pub = Many;
    type Id = PlaceId;
    type Value = PlaceView;
}

impl Owned for PlaceId {
    fn part(&self) -> Part {
        self.by.part
    }
}

/// Стоящий вопрос владельца `Part` о пути.
pub type StandingId = (Part, PathBuf);

impl Owned for StandingId {
    fn part(&self) -> Part {
        self.0
    }
}

/// Вопрос, который ждёт решения, пока не разрешён факт.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StandingView {
    pub title: String,
    /// Имя плашкой в начале пояснения.
    pub name: String,
    pub text: String,
    pub options: Vec<String>,
    /// Выбранный сначала вариант.
    pub primary: usize,
    /// Виден, пока в активной панели показан этот файл.
    pub shown: PathBuf,
}

pub struct Standing;

impl Key for Standing {
    type Pub = Many;
    type Id = StandingId;
    type Value = StandingView;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowView {
    pub width: f64,
    pub height: f64,
    /// Масштаб окна от системы.
    pub scale: f64,
    pub maximized: bool,
    pub focused: bool,
}

pub struct Window;

impl Key for Window {
    type Pub = ByExec;
    type Id = ();
    type Value = WindowView;
}

/// Что под указателем и что он захватил: область и место в ней.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HotView {
    pub over: Option<(AreaRef, Source)>,
    pub held: Option<(AreaRef, Source)>,
}

pub struct Hot;

impl Key for Hot {
    type Pub = ByExec;
    type Id = ();
    type Value = HotView;
}

/// Подсказка места под указателем; `None` - её нет.
pub type TipView = Option<Told>;

pub struct Tip;

impl Key for Tip {
    type Pub = ByExec;
    type Id = ();
    type Value = TipView;
}

/// Зажатые модификаторы.
pub struct Held;

impl Key for Held {
    type Pub = ByExec;
    type Id = ();
    type Value = Mods;
}

/// Корень проекта.
pub struct Project;

impl Key for Project {
    type Pub = ByExec;
    type Id = ();
    type Value = PathBuf;
}

/// Знаки наших работ: вид и с какого времени горит.
pub struct Working;

impl Key for Working {
    type Pub = ByExec;
    type Id = ();
    type Value = Vec<(Sign, Instant)>;
}

/// Что делают чужие процессы, за которыми следит компонент.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActivityView {
    pub sign: Sign,
    pub since: Instant,
    /// Сделанная доля в процентах, если процесс её сказал.
    pub percent: Option<u64>,
}

/// Знак чужих процессов компонента `Part`; `None` - они стоят.
pub struct Activity;

impl Key for Activity {
    type Pub = Many;
    type Id = Part;
    type Value = Option<ActivityView>;
}

impl Owned for Part {
    fn part(&self) -> Part {
        *self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackView {
    /// Видимые области сверху вниз.
    pub order: Vec<AreaRef>,
    /// Выбранный ребёнок корня.
    pub top: AreaRef,
    /// Лист спуска от `top`.
    pub focus: AreaRef,
    /// Куда клавиши вернутся от `top`, который их взял.
    pub beneath: Option<AreaRef>,
}

impl StackView {
    /// У кого клавиши, если не считать строки ввода, которая их взяла.
    pub fn ground(&self) -> &AreaRef {
        self.beneath.as_ref().unwrap_or(&self.top)
    }
}

pub struct Stack;

impl Key for Stack {
    type Pub = ByExec;
    type Id = ();
    type Value = StackView;
}

#[cfg(test)]
mod tests {
    use super::Rect;

    /// Половина точки - вверх и влево, как сдвиг рядов текста.
    #[test]
    fn half_point_goes_up() {
        let area = Rect::new(2.5, 10.5, 4.5, 2.0).area();
        assert_eq!(
            (area.left, area.top, area.width, area.height),
            (2, 10, 4, 2)
        );
    }
}
