//! Ключи исполнителя и семейства многих публикующих: области, места, стоящие вопросы.

use std::path::PathBuf;

use super::{
    Part,
    input::{Act, Context, Source},
    key::{ByExec, Key, Many, Owned},
};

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

    /// Прямоугольник `width` на `height` посередине этого.
    pub fn middle(&self, width: f64, height: f64) -> Rect {
        let (x, y) = ((self.width - width) / 2.0, (self.height - height) / 2.0);

        Rect::new(self.x + x, self.y + y, width, height)
    }
}

/// Область у своего владельца.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AreaId {
    Root,
    Frame,
    Editor,
    Text(PathBuf),
    Prompt,
    Modal,
    Menu,
    /// Окошко стоящего вопроса.
    Standing(StandingId),
    Tip,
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

/// Область редактора: сюда клавиши возвращаются, когда некуда больше.
pub const EDITOR: AreaRef = AreaRef {
    part: Part::Panes,
    area: AreaId::Editor,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AreaKind {
    /// Рамка окна: выше всех оверлеев, модальность её не держит.
    Frame,
    Pane,
    /// Строка ввода.
    Line,
    Overlay {
        /// Нажатие мимо закрывает.
        dismiss: bool,
        /// Нажатие мимо идёт дальше.
        passes: bool,
    },
    Tip,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub context: Context,
    /// Принимает набор текста.
    pub text: bool,
}

/// Каким действием и откуда открыта область.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub act: Act,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AreaView {
    pub parent: Option<AreaRef>,
    pub kind: AreaKind,
    pub origin: Option<Origin>,
    pub keys: Option<Keys>,
    /// Появившись, область берёт клавиши.
    pub take: bool,
    /// Какой ребёнок контейнера принимает клавиши.
    pub active: Option<AreaRef>,
    pub acts: &'static [Act],
}

impl AreaView {
    /// Область `kind` внутри `parent` без клавиш.
    pub fn plain(parent: AreaRef, kind: AreaKind) -> Self {
        AreaView {
            parent: Some(parent),
            kind,
            origin: None,
            keys: None,
            take: false,
            active: None,
            acts: &[],
        }
    }
}

pub struct Area;

impl Key for Area {
    type Pub = Many;
    type Id = AreaRef;
    type Value = AreaView;
}

/// Место области, которое дал родитель; корень и оверлеи кладут место сами.
pub struct Place;

impl Key for Place {
    type Pub = Many;
    type Id = (Part, AreaRef);
    type Value = Rect;
}

impl Owned for (Part, AreaRef) {
    fn part(&self) -> Part {
        self.0
    }
}

/// Желаемая высота области по её содержимому.
pub struct Wants;

impl Key for Wants {
    type Pub = Many;
    type Id = AreaRef;
    type Value = f64;
}

/// Стоящий вопрос владельца `Part` о пути.
pub type StandingId = (Part, PathBuf);

impl Owned for StandingId {
    fn part(&self) -> Part {
        self.0
    }
}

/// Вопрос, который ждёт решения, пока не разрешён факт.
#[derive(Clone, Debug, PartialEq)]
pub struct StandingView {
    pub title: String,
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
}

pub struct Window;

impl Key for Window {
    type Pub = ByExec;
    type Id = ();
    type Value = WindowView;
}

/// Корень проекта.
pub struct Project;

impl Key for Project {
    type Pub = ByExec;
    type Id = ();
    type Value = PathBuf;
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackView {
    /// Видимые области сверху вниз.
    pub order: Vec<AreaRef>,
    /// Выбранный ребёнок корня.
    pub top: AreaRef,
    /// Лист спуска от `top`.
    pub focus: AreaRef,
}

pub struct Stack;

impl Key for Stack {
    type Pub = ByExec;
    type Id = ();
    type Value = StackView;
}
