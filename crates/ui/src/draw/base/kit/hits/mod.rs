//! Карта попаданий кадра: каждый нажимаемый и наводимый элемент при отрисовке оставляет в ней
//! своё место, слой, что он такое (`Target`), его роль, отключён ли он и подсказку. Вид
//! указателя и подсветка выводятся из роли одной таблицей (`look`). Наведение, нажатие, вид
//! указателя, подсветка и подсказка берутся только из карты прошлого кадра.

use std::{sync::Arc, time::Instant};

use winit::window::ResizeDirection;

use super::Canvas;
use crate::draw::base::{Painter, Rect};

mod target;

pub use target::{BarButton, EmptyItem, FindButton, SearchToggle, Target, WelcomeSpot, ZoomButton};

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

/// Подсказка элемента.
#[derive(Clone, Debug, PartialEq)]
pub enum Tip {
    /// Замечание карточкой `info`: текст и ошибка ли это (текст красный).
    Problem { text: Arc<str>, error: bool },
    /// Кнопка: название и сочетание её действия плашкой справа от неё (`Painter::button_tip`).
    Button {
        name: &'static str,
        act: Option<crate::keys::Act>,
    },
    /// Строка плашкой под элементом (`Painter::button_tip`) после `TEXT_DELAY` неподвижного
    /// наведения.
    Text(Arc<str>),
}

/// Ожидание подсказки: элемент под указателем и когда покажется его подсказка, когда подсказка
/// была показана последний раз.
#[derive(Default)]
pub(crate) struct TipWait {
    over: Option<(Target, Instant)>,
    shown: Option<Instant>,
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
}

impl Painter {
    /// Оставляет в карте кадра элемент `target` роли `role` на месте `rect` холста `canvas`, в
    /// его слое: видимая в холсте часть, в пикселях окна. При отрисовке другой панели элементы
    /// не оставляются: она вся - одно место.
    pub(in crate::draw::base) fn hit(
        &mut self,
        canvas: &Canvas,
        rect: Rect,
        target: Target,
        role: Role,
    ) {
        self.put(canvas, rect, (target, role, false), None);
    }

    /// То же для элемента, отключённого при `disabled`.
    pub(in crate::draw::base) fn hit_off(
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
    pub(in crate::draw::base) fn hit_tip(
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
    pub(in crate::draw::base) fn tip(&mut self, target: Target, tip: Tip) {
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
    pub(in crate::draw::base) fn surface(&mut self, canvas: &Canvas, rect: Rect) {
        self.hit(canvas, rect, Target::Zone(Zone::Float), Role::Area);
    }

    /// Новый кадр: карта собирается заново.
    pub fn begin(&mut self) {
        #[cfg(any(test, feature = "drawn"))]
        crate::draw::base::drawn::clear();
        self.hits.hits.clear();
        self.fields.clear();
        self.grid.clear();
        self.links.clear();
    }
}
