//! Окошко веток под кнопкой ветки в заголовке: поле запроса, действия, группы веток и подвал.

use super::{
    EMPTY_LIST_TEXT, FieldState, GhostButton, LIST_FOOTER_HEIGHT, Painter, RowBackground, RowState,
    Surface, field::FieldBorder,
};
use crate::{
    draw::{
        Face, FieldLayout, FloatingShape, HAIRLINE_ALPHA, Icon, InputView, PixelRect, Rect, Size,
        UiStyle, canvas::blend,
    },
    keys::KeyAction,
    text::{UiText, t},
};

/// Размеры окошка при масштабе 1: ширина, поле запроса с отступами вокруг, строка списка и черта
/// между действиями и ветками, отступы.
const WIDTH: f32 = 420.0;
const FIELD: f32 = 28.0;
const FIELD_MARGIN: f32 = 8.0;
const FIELD_TEXT: f32 = 28.0;
const ROW: f32 = 24.0;
const SEPARATOR: f32 = 11.0;
const INSET: f32 = 4.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
/// Наибольшая высота списка: столько строк.
const MAX_ROWS: f32 = 18.0;

/// Строка окошка веток.
#[derive(Clone, Debug, PartialEq)]
pub enum BranchLine<'a> {
    Action {
        icon: Icon,
        label: &'a str,
        key: Option<KeyAction>,
        /// Сведения справа вместо клавиши.
        note: &'a str,
    },
    Separator,
    /// Шапка группы.
    Group(&'a str),
    Branch(BranchRow<'a>),
    /// Сколько веток не показано.
    More(&'a str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct BranchRow<'a> {
    pub name: &'a str,
    /// Какие символы имени совпали с набранным.
    pub marks: &'a [usize],
    pub is_current: bool,
    /// Ветка открыта в другой рабочей копии.
    pub is_in_worktree: bool,
    /// Сколько коммитов не отправлено и сколько не забрано.
    pub ahead: usize,
    pub behind: usize,
}

impl BranchLine<'_> {
    /// Выбирают ли эту строку.
    pub fn is_choice(&self) -> bool {
        matches!(self, BranchLine::Action { .. } | BranchLine::Branch(_))
    }
}

/// Верх и низ каждой строки списка от его начала, в пикселях.
pub fn branch_row_edges(
    style: &UiStyle,
    is_separator: impl Iterator<Item = bool>,
) -> Vec<(f64, f64)> {
    let mut top = 0;
    let edges = is_separator.map(|is_separator| {
        let start = top;
        top += style.scale.size(if is_separator { SEPARATOR } else { ROW });

        (start as f64, top as f64)
    });

    edges.collect()
}

/// Раскладка окошка веток. Места отсчитываются от угла области под заголовком.
pub struct BranchesLayout {
    pub rect: Rect,
    /// Верх списка в окошке и его высота.
    list_top: i32,
    pub list_height: usize,
    area_width: usize,
}

impl BranchesLayout {
    /// Раскладывает окошко под кнопкой ветки с левым краем `left` в области `area`; строки списка
    /// занимают `content_height`.
    pub fn new(painter: &Painter, area: PixelRect, (left, content_height): (f32, f64)) -> Self {
        let scale = painter.style.scale;
        let list_top = scale.size(FIELD_MARGIN) + scale.size(FIELD) + scale.size(INSET);
        let bottom_height = scale.size(INSET) + scale.size(LIST_FOOTER_HEIGHT);
        let room = area
            .height
            .saturating_sub(list_top + bottom_height + scale.size(PAD));
        let row_height = scale.size(ROW);
        let max_height = ((MAX_ROWS * ROW * scale.ui) as usize)
            .min(room)
            .max(row_height);
        let list_height = (content_height as usize).clamp(row_height, max_height);
        let width = painter.scaled(WIDTH).min(area.width as f32);
        let left = left.min(area.width as f32 - width).max(0.0);

        BranchesLayout {
            rect: Rect {
                left,
                top: 0,
                width,
                height: list_top + list_height + bottom_height,
            },
            list_top: list_top as i32,
            list_height,
            area_width: area.width,
        }
    }

    fn field_rect(&self, painter: &Painter) -> Rect {
        let margin = painter.scaled(FIELD_MARGIN);

        Rect {
            left: self.rect.left + margin,
            top: painter.style.scale.size(FIELD_MARGIN) as i32,
            width: self.rect.width - 2.0 * margin,
            height: painter.style.scale.size(FIELD),
        }
    }

    /// Поле запроса.
    pub fn field(&self, painter: &Painter) -> FieldLayout {
        let rect = self.field_rect(painter);
        let left = rect.left + painter.scaled(FIELD_TEXT);

        FieldLayout {
            rect,
            text: (left, (rect.right() - painter.scaled(PAD) - left).max(0.0)),
            face: Face::Mono,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        }
    }

    /// Что под точкой. `row` - строка списка под высотой точки: её номер и сама строка.
    pub fn under(
        &self,
        painter: &Painter,
        (x, y): (f64, f64),
        row: Option<(usize, &BranchLine)>,
    ) -> BranchesSpot {
        if !self.rect.contains((x, y)) {
            return BranchesSpot::Outside;
        }
        if self.field_rect(painter).contains((x, y)) {
            return BranchesSpot::Field;
        }
        let right = self.rect.right() - painter.scaled(INSET);
        let is_inside_list = x >= f64::from(self.rect.left + painter.scaled(INSET))
            && x < f64::from(right)
            && self.list_y(y).is_some();
        match row.filter(|(_, line)| is_inside_list && line.is_choice()) {
            Some((row, BranchLine::Branch(_))) if x >= f64::from(right - painter.scaled(ROW)) => {
                BranchesSpot::Menu(row)
            }
            Some((row, _)) => BranchesSpot::Line(row),
            None => BranchesSpot::Background,
        }
    }

    /// Высота точки окошка от верха списка; `None` - точка выше или ниже него.
    pub fn list_y(&self, y: f64) -> Option<f64> {
        let y = y - f64::from(self.list_top);

        (0.0..self.list_height as f64).contains(&y).then_some(y)
    }

    /// Высота места `y` списка от верха области под заголовком.
    pub fn window_y(&self, y: f64) -> f64 {
        f64::from(self.list_top) + y
    }

    /// Рисует окошко; строки `lines` - номер, строка и верх от верха списка.
    pub fn paint<'a>(
        &self,
        painter: &mut Painter,
        view: &BranchesView,
        lines: impl Iterator<Item = (usize, &'a BranchLine<'a>, i32)>,
        hovered: Option<BranchesSpot>,
    ) {
        let scale = painter.style.scale;
        let rect = self.rect;
        painter.float(rect, FloatingShape::Dialog);
        self.paint_field(painter, view.input);
        let list = PixelRect {
            left: 0,
            top: self.list_top as usize,
            width: self.area_width,
            height: self.list_height,
        };
        let row_height = scale.size(ROW);
        let edges = (
            rect.left + painter.scaled(INSET),
            rect.right() - painter.scaled(INSET),
        );
        painter.viewport(list, |painter| {
            let mut is_empty = true;
            for (index, line, top) in lines {
                is_empty = false;
                let state = RowMarks {
                    is_selected: index == view.selected,
                    is_hovered: matches!(
                        hovered,
                        Some(BranchesSpot::Line(row) | BranchesSpot::Menu(row)) if row == index
                    ),
                    is_menu_hovered: hovered == Some(BranchesSpot::Menu(index)),
                };
                painter.branch_line(line, (edges, top, row_height), state);
            }
            if is_empty {
                painter.list_empty((edges, 0, row_height), t(EMPTY_LIST_TEXT));
            }
        });
        let footer_height = scale.size(LIST_FOOTER_HEIGHT);
        let footer = Rect {
            top: rect.top + (rect.height - footer_height) as i32,
            height: footer_height,
            ..rect
        };
        let keys = [
            (KeyAction::ListAccept, view.accept),
            (KeyAction::CaretRight, view.menu),
        ];
        let keys = &keys[..if view.menu.is_empty() { 1 } else { 2 }];
        painter.list_foot(footer, keys, view.counter);
    }

    fn paint_field(&self, painter: &mut Painter, input: InputView) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let layout = self.field(painter);
        let rect = layout.rect;
        let state = FieldState {
            focus: true,
            ..FieldState::default()
        };
        let is_empty = input.text.is_empty();
        painter.field(layout, input, state);
        let icon_row = (rect.left + painter.scaled(PAD), rect.top, rect.height);
        painter.icon(Icon::Search, Size::S16, icon_row, theme.dim);
        if is_empty {
            let top = scale.centered(Face::Body, rect.top, rect.height);
            let at = (layout.text.0 + painter.scaled(2.0), top);
            painter.write(Face::Body, t(UiText::BranchOrAction), at, theme.dim);
        }
    }
}

#[derive(Clone, Copy)]
struct RowMarks {
    is_selected: bool,
    is_hovered: bool,
    /// Указатель на стрелке, которая открывает меню ветки.
    is_menu_hovered: bool,
}

impl Painter<'_> {
    fn branch_line(
        &mut self,
        line: &BranchLine,
        (edges, top, height): ((f32, f32), i32, usize),
        marks: RowMarks,
    ) {
        let (theme, scale) = (self.style.theme, self.style.scale);
        let left = edges.0 + self.scaled(PAD);
        let right = edges.1 - self.scaled(PAD);
        if line.is_choice() {
            self.row(RowBackground {
                rect: Rect {
                    left: edges.0,
                    top,
                    width: edges.1 - edges.0,
                    height,
                },
                mark: match marks.is_selected {
                    true => RowState::Selected,
                    false => RowState::Plain,
                },
                hovered: marks.is_hovered,
                surface: Surface::Raised,
            });
        }
        match line {
            BranchLine::Separator => {
                let color = blend(theme.raised, theme.text, HAIRLINE_ALPHA);
                let middle = top + scale.size(SEPARATOR) as i32 / 2;
                (self.out).fill((left, right), middle, scale.size(1.0), color);
            }
            BranchLine::Group(title) => {
                let at = (left, scale.centered(Face::Label, top, height));
                self.write(Face::Label, title, at, theme.muted);
            }
            BranchLine::More(text) => {
                let left = left + scale.icon(Size::S16) + self.scaled(GAP);
                let at = (left, scale.centered(Face::Caption, top, height));
                self.write(Face::Caption, text, at, theme.dim);
            }
            BranchLine::Action {
                icon,
                label,
                key,
                note,
            } => {
                self.icon(*icon, Size::S16, (left, top, height), theme.muted);
                let text_left = left + scale.icon(Size::S16) + self.scaled(GAP);
                let shortcut = key.map_or("", |key| self.style.keys.get(key));
                let aside = if note.is_empty() { shortcut } else { note };
                let aside_left =
                    self.row_aside((Face::Small, aside), (right, top, height), theme.dim);
                let room = aside_left - self.scaled(PAD) - text_left;
                let label = self.fonts.fit(Face::Body, label, room, scale);
                let at = (text_left, scale.centered(Face::Body, top, height));
                self.out.text(&label, at, theme.text);
            }
            BranchLine::Branch(branch) => {
                self.branch_row(branch, (left, right, top, height), marks);
            }
        }
    }

    fn branch_row(
        &mut self,
        branch: &BranchRow,
        (left, right, top, height): (f32, f32, i32, usize),
        marks: RowMarks,
    ) {
        let (theme, scale) = (self.style.theme, self.style.scale);
        let icon = match () {
            () if branch.is_current => Icon::Check,
            () if branch.is_in_worktree => Icon::Database,
            () => Icon::Branch,
        };
        self.icon(icon, Size::S16, (left, top, height), theme.dim);
        let mut right = right;
        if marks.is_selected || marks.is_hovered {
            let side = scale.size(ROW);
            let button = Rect {
                left: right + self.scaled(PAD) - side as f32,
                top,
                width: side as f32,
                height: side,
            };
            let ghost = GhostButton {
                rect: button,
                radius: 4.0,
                surface: theme.raised,
                hovered: marks.is_menu_hovered,
                is_on: false,
                disabled: false,
            };
            self.icon_button((Icon::ChevronRight, theme.muted), ghost);
            right = button.left;
        }
        let gap = self.scaled(4.0);
        for (arrow, count, color) in [
            ('↓', branch.behind, theme.info),
            ('↑', branch.ahead, theme.added),
        ] {
            if count > 0 {
                let text = format!("{arrow}{count}");
                right = self.row_aside((Face::Small, &text), (right, top, height), color) - gap;
            }
        }
        let note = match () {
            () if branch.is_current => t(UiText::Current),
            () if branch.is_in_worktree => t(UiText::InWorktree),
            () => "",
        };
        let note_left = self.row_aside((Face::Caption, note), (right, top, height), theme.dim);
        let text_left = left + scale.icon(Size::S16) + self.scaled(GAP);
        let room = note_left - self.scaled(PAD) - text_left;
        let name = self.fonts.fit(Face::Mono, branch.name, room, scale);
        let at = (text_left, scale.centered(Face::Mono, top, height));
        self.out.text(&name, at, theme.text);
        self.underline(Face::Mono, (name.text(), branch.name, branch.marks), at);
    }
}

/// Что в окошке веток под точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchesSpot {
    Outside,
    /// Фон окошка: шапка группы, подвал, поля.
    Background,
    Field,
    Line(usize),
    /// Стрелка строки, которая открывает меню ветки.
    Menu(usize),
}

/// Что показывает окошко веток.
pub struct BranchesView<'a> {
    pub input: InputView<'a>,
    /// Выбранная строка.
    pub selected: usize,
    /// Подпись подвала справа: сколько показано.
    pub counter: &'a str,
    /// Что делает Enter с выбранной строкой.
    pub accept: &'a str,
    /// Подпись клавиши меню; пусто - у выбранной строки его нет.
    pub menu: &'a str,
}
