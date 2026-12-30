//! Список языков с поиском: у правила на экране настроек и над строкой состояния. Второй стоит с
//! меню правила для таких же файлов, как показанный.

use super::{
    EMPTY_LIST_TEXT, FieldState, Painter, RowBackground, RowState, Surface,
    button::narrowed,
    field::FieldBorder,
    segments::{SEGMENT_INSET, SegmentState},
};
use crate::{
    draw::{Face, FieldLayout, Fit, FloatingShape, Icon, InputView, PixelRect, Rect, Size},
    keys::KeyAction,
    text::{Phrase, UiText, shown, t},
};

/// Размеры при масштабе 1: ширина списка, поле поиска с полями вокруг и промежутком под ним, строка
/// (такой же высоты и заголовок группы), черта с полями, подвал, поле списка и строки.
const WIDTH: f32 = 320.0;
const FIELD: f32 = 28.0;
const FIELD_MARGIN: f32 = 8.0;
const FIELD_GAP: f32 = 4.0;
const FIELD_TEXT: f32 = 28.0;
const ROW: f32 = 24.0;
const SEPARATOR: f32 = 9.0;
const NOTE: f32 = 26.0;
const INSET: f32 = 4.0;
const PAD: f32 = 8.0;
/// Место отметки нынешнего языка и промежуток после значка.
const CHECK_ROOM: f32 = 24.0;
const ICON_GAP: f32 = 8.0;
/// Промежуток между списком и тем, у чего он раскрыт, и поле до края окна.
const OFFSET: f32 = 4.0;
const STATUS_OFFSET: f32 = 6.0;
const MARGIN: f32 = 8.0;
/// Сколько строк видно самое большее: у правила и над строкой состояния.
const RULE_ROWS: usize = 12;
const STATUS_ROWS: usize = 8;

/// Меню правила: ширина, строка с шаблоном, место переключателя и его поле сверху.
const MENU_WIDTH: f32 = 340.0;
const MENU_ROW: f32 = 40.0;
const MENU_SCOPE: f32 = 36.0;
const SCOPE_TOP: f32 = 4.0;
const SEGMENTS: f32 = 28.0;

/// Строка списка.
#[derive(Clone, Debug, PartialEq)]
pub enum LanguageRow {
    /// Заголовок группы: его не выбирают.
    Group(String),
    Language(LanguageOption),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LanguageOption {
    pub icon: Icon,
    pub name: String,
    /// Пометка у правого края.
    pub aside: String,
    /// Язык выбран сейчас.
    pub is_chosen: bool,
}

/// Что под списком.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageListFoot {
    /// Клавиши и сколько строк ниже видимых.
    Keys,
    /// Пункт "Всегда открывать такие файлы как…"; `is_open` - его меню раскрыто.
    AlwaysOpenAs { is_open: bool },
}

pub struct LanguageListView<'a> {
    pub input: InputView<'a>,
    /// Найденные языки с заголовками групп.
    pub rows: &'a [LanguageRow],
    /// Строка, которую выберет Enter; `None` - выбран пункт под списком.
    pub selected: Option<usize>,
    /// На сколько строк прокручен список.
    pub scroll: f32,
    pub foot: LanguageListFoot,
    /// Стоит ли перед значками место отметки нынешнего языка.
    pub has_checks: bool,
}

impl LanguageListView<'_> {
    fn language_count(&self) -> usize {
        let is_language = |row: &&LanguageRow| matches!(row, LanguageRow::Language(_));

        self.rows.iter().filter(is_language).count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageListSpot {
    Field,
    /// Строка с этим номером: язык.
    Row(usize),
    /// Пункт под списком.
    AlwaysOpenAs,
    /// Место списка, где нечего нажать.
    Inside,
}

/// Раскладка списка от угла того же прямоугольника, что и место, у которого он раскрыт.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LanguageListLayout {
    pub rect: Rect,
    list_top: i32,
    /// Сколько строк видно.
    pub page: usize,
}

impl LanguageListLayout {
    /// Раскладывает список из `count` строк под управлением `select`, а если снизу места меньше, чем
    /// сверху, - над ним. `area` - размер экрана настроек.
    pub fn near(
        painter: &Painter,
        select: Rect,
        (area_width, area_height): (f32, usize),
        count: usize,
    ) -> Self {
        let scale = painter.style.scale;
        let (offset, margin) = (scale.size(OFFSET) as i32, scale.size(MARGIN) as i32);
        let select_bottom = select.top + select.height as i32;
        let room_below = area_height as i32 - margin - select_bottom - offset;
        let room_above = select.top - offset - margin;
        let wanted_height = Self::height(painter, count.clamp(1, RULE_ROWS), NOTE) as i32;
        let is_below = wanted_height <= room_below || room_below >= room_above;
        let room = if is_below { room_below } else { room_above };
        let page = Self::fitting_rows(painter, (count, RULE_ROWS), room, NOTE);
        let height = Self::height(painter, page, NOTE);
        let top = match is_below {
            true => select_bottom + offset,
            false => select.top - offset - height as i32,
        };
        // В совсем низком экране список заходит на саму строку, но остаётся виден.
        let max_top = area_height as i32 - margin - height as i32;
        let width = painter.scaled(WIDTH).min(area_width);
        let max_left = area_width - painter.scaled(MARGIN) - width;

        Self::at(
            painter,
            Rect {
                left: select.left.min(max_left).max(0.0),
                top: top.min(max_top).max(0),
                width,
                height,
            },
            page,
        )
    }

    /// Раскладывает список над пунктом `item` строки состояния; правые края у них общие.
    pub fn above(painter: &Painter, item: Rect, count: usize) -> Self {
        let scale = painter.style.scale;
        let bottom = item.top - scale.size(STATUS_OFFSET) as i32;
        let room = bottom - scale.size(MARGIN) as i32;
        let page = Self::fitting_rows(painter, (count, STATUS_ROWS), room, ROW);
        let height = Self::height(painter, page, ROW);
        // Пункт лежит внутри окна, поэтому и список слева от его края не шире окна.
        let width = painter.scaled(WIDTH).min(item.right());

        Self::at(
            painter,
            Rect {
                left: (item.right() - width).max(0.0),
                top: (bottom - height as i32).max(0),
                width,
                height,
            },
            page,
        )
    }

    fn at(painter: &Painter, rect: Rect, page: usize) -> Self {
        LanguageListLayout {
            rect,
            list_top: rect.top + Self::head(painter) as i32,
            page,
        }
    }

    fn head(painter: &Painter) -> usize {
        let parts = [FIELD_MARGIN, FIELD, FIELD_GAP].map(|part| painter.style.scale.size(part));

        parts.iter().sum()
    }

    fn height(painter: &Painter, rows: usize, foot: f32) -> usize {
        let scale = painter.style.scale;
        let foot = [SEPARATOR, foot, INSET].map(|part| scale.size(part));

        Self::head(painter) + rows * scale.size(ROW) + foot.iter().sum::<usize>()
    }

    /// Сколько строк из `count` видно в месте высотой `room`: хотя бы одна.
    fn fitting_rows(
        painter: &Painter,
        (count, max_rows): (usize, usize),
        room: i32,
        foot: f32,
    ) -> usize {
        let rows_room = (room - Self::height(painter, 0, foot) as i32).max(0) as usize;
        let fitting_rows = rows_room / painter.style.scale.size(ROW);

        count.clamp(1, max_rows).min(fitting_rows).max(1)
    }

    fn row_rect(&self, painter: &Painter, top: i32) -> Rect {
        let inset = painter.scaled(INSET);

        Rect {
            left: self.rect.left + inset,
            top,
            width: self.rect.width - 2.0 * inset,
            height: painter.style.scale.size(ROW),
        }
    }

    /// Верх подвала: черты под строками.
    fn foot_top(&self, painter: &Painter) -> i32 {
        self.list_top + (self.page * painter.style.scale.size(ROW)) as i32
    }

    /// Пункт под списком.
    fn always_open_rect(&self, painter: &Painter) -> Rect {
        let separator = painter.style.scale.size(SEPARATOR) as i32;

        self.row_rect(painter, self.foot_top(painter) + separator)
    }

    pub fn field(&self, painter: &Painter) -> FieldLayout {
        let scale = painter.style.scale;
        let margin = painter.scaled(FIELD_MARGIN);
        let rect = Rect {
            left: self.rect.left + margin,
            top: self.rect.top + scale.size(FIELD_MARGIN) as i32,
            width: self.rect.width - 2.0 * margin,
            height: scale.size(FIELD),
        };
        let left = rect.left + painter.scaled(FIELD_TEXT);
        // Справа стоит число найденных.
        let count_room = painter.width(Face::Small, "000") + 2.0 * painter.scaled(PAD);

        FieldLayout {
            rect,
            text: (left, (rect.right() - count_room - left).max(0.0)),
            face: Face::Body,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        }
    }

    /// Что в списке под точкой `at`; `None` - точка мимо него.
    pub fn under(
        &self,
        painter: &Painter,
        view: &LanguageListView,
        at: (f64, f64),
    ) -> Option<LanguageListSpot> {
        if !self.rect.contains(at) {
            return None;
        }
        if self.field(painter).rect.contains(at) {
            return Some(LanguageListSpot::Field);
        }
        let has_foot_item = view.foot != LanguageListFoot::Keys;
        if has_foot_item && self.always_open_rect(painter).contains(at) {
            return Some(LanguageListSpot::AlwaysOpenAs);
        }
        let row_height = painter.style.scale.size(ROW);
        let list = Rect {
            height: self.page * row_height,
            ..self.row_rect(painter, self.list_top)
        };
        let y = (at.1 - f64::from(self.list_top)) / row_height as f64 + f64::from(view.scroll);

        Some(match view.rows.get(y as usize) {
            Some(LanguageRow::Language(_)) if list.contains(at) => {
                LanguageListSpot::Row(y as usize)
            }
            _ => LanguageListSpot::Inside,
        })
    }

    pub fn paint(
        &self,
        painter: &mut Painter,
        view: &LanguageListView,
        hovered: Option<LanguageListSpot>,
    ) {
        painter.float(self.rect, FloatingShape::Popup);
        self.paint_field(painter, view);
        let row_height = painter.style.scale.size(ROW);
        let list = PixelRect {
            left: 0,
            top: self.list_top.max(0) as usize,
            width: self.rect.right().ceil() as usize,
            height: self.page * row_height,
        };
        painter.viewport(list, |painter| {
            if view.rows.is_empty() {
                let row = self.row_rect(painter, 0);
                let edges = (row.left, row.right());
                painter.list_empty((edges, 0, row_height), t(EMPTY_LIST_TEXT));
            }
            let first = view.scroll.max(0.0) as usize;
            let rows = view.rows.iter().enumerate();
            for (index, row) in rows.skip(first).take(self.page + 1) {
                let top = ((index as f32 - view.scroll) * row_height as f32).round() as i32;
                if top >= list.height as i32 {
                    break;
                }
                let rect = self.row_rect(painter, top);
                let is_hovered = hovered == Some(LanguageListSpot::Row(index));
                match row {
                    LanguageRow::Group(title) => paint_group(painter, title, rect),
                    LanguageRow::Language(language) => paint_language(
                        painter,
                        (language, view.has_checks),
                        rect,
                        (view.selected == Some(index), is_hovered),
                    ),
                }
            }
        });
        self.paint_foot(painter, view, hovered);
    }

    fn paint_field(&self, painter: &mut Painter, view: &LanguageListView) {
        let theme = painter.style.theme;
        let layout = self.field(painter);
        let rect = layout.rect;
        let state = FieldState {
            focus: true,
            ..FieldState::default()
        };
        painter.field(layout, view.input, state);
        let padding = painter.scaled(PAD);
        let icon_row = (rect.left + padding, rect.top, rect.height);
        painter.icon(Icon::Search, Size::S16, icon_row, theme.dim);
        if view.input.text.is_empty() {
            painter.field_hint(layout, t(UiText::FindLanguage));
        }
        let count = view.language_count().to_string();
        let edges = (rect.left, rect.right() - padding);
        painter.row_aside(
            (Face::Small, &count),
            (edges, rect.top, rect.height),
            theme.dim,
        );
    }

    fn paint_foot(
        &self,
        painter: &mut Painter,
        view: &LanguageListView,
        hovered: Option<LanguageListSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let foot_top = self.foot_top(painter);
        paint_separator(painter, self.rect, foot_top);
        let left = self.rect.left + painter.scaled(INSET + PAD);
        match view.foot {
            LanguageListFoot::Keys => {
                let last_visible = view.scroll.max(0.0) as usize + self.page;
                let is_language = |row: &&LanguageRow| matches!(row, LanguageRow::Language(_));
                let keys = &painter.style.keys;
                let note = Phrase::LanguageListNote {
                    accept: shown(keys.get(KeyAction::ListAccept)),
                    close: shown(keys.get(KeyAction::CommonCancel)),
                    below: (view.rows.iter().skip(last_visible))
                        .filter(is_language)
                        .count(),
                }
                .to_string();
                let room = self.rect.width - 2.0 * painter.scaled(INSET + PAD);
                paint_note(painter, &note, (left, foot_top, room));
            }
            LanguageListFoot::AlwaysOpenAs { is_open } => {
                let rect = self.always_open_rect(painter);
                let is_selected = view.selected.is_none();
                let colors = painter.row(RowBackground {
                    rect,
                    mark: match is_selected {
                        true => RowState::Selected,
                        false => RowState::Plain,
                    },
                    hovered: is_open || hovered == Some(LanguageListSpot::AlwaysOpenAs),
                    surface: Surface::Raised,
                });
                let row = |left| (left, rect.top, rect.height);
                painter.icon(Icon::Link, Size::S16, row(left), theme.muted);
                let icon_width = scale.icon(Size::S16);
                let chevron_left = rect.right() - painter.scaled(PAD) - icon_width;
                painter.icon(
                    Icon::ChevronRight,
                    Size::S16,
                    row(chevron_left),
                    colors.faint,
                );
                let text_left = left + icon_width + painter.scaled(ICON_GAP);
                let row = ((text_left, chevron_left), rect.top, rect.height);
                let label = (Face::Body, t(UiText::AlwaysOpenAs));
                painter.write_row(label, row, Fit::CutEnd, theme.text);
            }
        }
    }
}

/// Черта под строками окошка `rect` с полями вокруг; `top` - верх места черты.
fn paint_separator(painter: &mut Painter, rect: Rect, top: i32) {
    let scale = painter.style.scale;
    let padding = painter.scaled(INSET + PAD);
    let edges = (rect.left + padding, rect.right() - padding);
    let color = painter.raised_hair();
    let line_top = top + scale.size(INSET) as i32;
    painter.out.fill(edges, line_top, scale.size(1.0), color);
}

/// Пояснение под чертой, место которой начинается на высоте `foot_top`.
fn paint_note(painter: &mut Painter, note: &str, (left, foot_top, room): (f32, i32, f32)) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let top = foot_top + scale.size(SEPARATOR) as i32;
    let row = ((left, left + room), top, scale.size(NOTE));
    painter.write_row((Face::Caption, note), row, Fit::CutEnd, theme.dim);
}

fn paint_group(painter: &mut Painter, title: &str, rect: Rect) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let padding = painter.scaled(PAD);
    // Заголовок ближе к своим строкам, чем к чужим.
    let top = rect.top + scale.size(2.0) as i32;
    let edges = (rect.left + padding, rect.right() - padding);
    let row = (edges, top, rect.height);
    painter.write_row((Face::Label, title), row, Fit::CutEnd, theme.muted);
}

fn paint_language(
    painter: &mut Painter,
    (language, has_checks): (&LanguageOption, bool),
    rect: Rect,
    (is_selected, is_hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let colors = painter.row(RowBackground {
        rect,
        mark: match is_selected {
            true => RowState::Selected,
            false => RowState::Plain,
        },
        hovered: is_hovered,
        surface: Surface::Raised,
    });
    let padding = painter.scaled(PAD);
    let mut left = rect.left + padding;
    if has_checks {
        if language.is_chosen {
            let row = (left, rect.top, rect.height);
            painter.icon(Icon::Check, Size::S16, row, theme.text);
        }
        left += painter.scaled(CHECK_ROOM);
    }
    let icon_color = match is_selected {
        true => theme.text,
        false => theme.muted,
    };
    let row = (left, rect.top, rect.height);
    painter.icon(language.icon, Size::S16, row, icon_color);
    left += scale.icon(Size::S16) + painter.scaled(ICON_GAP);
    let row_of = |edges| (edges, rect.top, rect.height);
    let aside_row = row_of((left, rect.right() - padding));
    let aside = (Face::Small, &*language.aside);
    let right = painter.row_aside(aside, aside_row, colors.faint) - padding;
    let name = (Face::Body, &*language.name);
    painter.write_row(name, row_of((left, right)), Fit::CutEnd, theme.text);
}

/// Пункт меню правила: какие файлы оно назовёт.
#[derive(Clone, Debug, PartialEq)]
pub struct RulePattern {
    pub icon: Icon,
    pub label: UiText,
    pub pattern: String,
}

/// Меню правила для файлов, похожих на показанный.
pub struct RuleMenuView<'a> {
    pub patterns: &'a [RulePattern],
    /// Строка, выбранная клавишами.
    pub selected: Option<usize>,
    /// Правило - для этого проекта, а не для всех; `None` - проекта нет, и выбирать не из чего.
    pub is_for_project: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleMenuSpot {
    Pattern(usize),
    /// Сегмент переключателя: `true` - "для этого проекта".
    Scope(bool),
    Inside,
}

/// Раскладка меню правила - слева от списка языков.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuleMenuLayout {
    pub rect: Rect,
    /// Какие шаблоны видны: в низком окне - те, среди которых выбранный.
    patterns: (usize, usize),
    /// Верх черты под строками и верх переключателя.
    separator_top: i32,
    scope_top: i32,
}

/// Подписи переключателя: для этого проекта и для всех.
const SCOPES: [(bool, UiText); 2] = [
    (true, UiText::ForThisProject),
    (false, UiText::ForAllProjects),
];

impl RuleMenuLayout {
    /// Раскладывает меню `pattern_count` шаблонов, из которых выбран `selected`, у списка `list`.
    pub fn new(
        painter: &Painter,
        list: Rect,
        (pattern_count, selected): (usize, Option<usize>),
    ) -> Self {
        let scale = painter.style.scale;
        let bottom = list.top + list.height as i32 - scale.size(OFFSET) as i32;
        let fixed_height = [ROW, SEPARATOR, ROW, MENU_SCOPE, NOTE, INSET, INSET];
        let fixed_height: usize = fixed_height.iter().map(|size| scale.size(*size)).sum();
        let rows_room = (bottom.max(0) as usize).saturating_sub(fixed_height);
        let shown_count = (rows_room / scale.size(MENU_ROW)).clamp(1, pattern_count.max(1));
        let shown_count = shown_count.min(pattern_count);
        let first = (selected.unwrap_or(0) + 1).saturating_sub(shown_count);
        let rows = scale.size(ROW) + shown_count * scale.size(MENU_ROW);
        let separator_top = scale.size(INSET) + rows;
        let scope_top = separator_top + scale.size(SEPARATOR) + scale.size(ROW);
        let height = scope_top + scale.size(MENU_SCOPE) + scale.size(NOTE) + scale.size(INSET);
        let offset = painter.scaled(OFFSET);
        let width = painter.scaled(MENU_WIDTH).min(list.right());
        let top = (bottom - height as i32).max(0);
        // В узком окне меню ложится поверх списка.
        let left = (list.left - offset - width).max(0.0);

        RuleMenuLayout {
            rect: Rect {
                left,
                top,
                width,
                height,
            },
            patterns: (first, first + shown_count),
            separator_top: top + separator_top as i32,
            scope_top: top + scope_top as i32,
        }
    }

    fn pattern_rect(&self, painter: &Painter, index: usize) -> Rect {
        let (scale, inset) = (painter.style.scale, painter.scaled(INSET));
        let row_height = scale.size(MENU_ROW);
        let rows_top = self.rect.top + (scale.size(INSET) + scale.size(ROW)) as i32;

        Rect {
            left: self.rect.left + inset,
            top: rows_top + ((index - self.patterns.0) * row_height) as i32,
            width: self.rect.width - 2.0 * inset,
            height: row_height,
        }
    }

    /// Рамка переключателя и его сегменты.
    fn segments(&self, painter: &Painter) -> (Rect, [Rect; 2]) {
        let scale = painter.style.scale;
        let labels = SCOPES.map(|(_, label)| t(label));

        let padding = painter.scaled(INSET + PAD);
        let corner = (
            self.rect.left + padding,
            self.scope_top + scale.size(SCOPE_TOP) as i32,
        );

        painter.segments_at(
            (corner, self.rect.width - 2.0 * padding),
            labels.map(|label| (label, "")),
        )
    }

    pub fn under(
        &self,
        painter: &Painter,
        view: &RuleMenuView,
        at: (f64, f64),
    ) -> Option<RuleMenuSpot> {
        if !self.rect.contains(at) {
            return None;
        }
        let pattern = (self.patterns.0..self.patterns.1.min(view.patterns.len()))
            .find(|&index| self.pattern_rect(painter, index).contains(at))
            .map(RuleMenuSpot::Pattern);
        let (_, segments) = self.segments(painter);
        let scope = (SCOPES.iter().zip(segments))
            .find(|(_, rect)| rect.contains(at))
            .filter(|_| view.is_for_project.is_some())
            .map(|((is_for_project, _), _)| RuleMenuSpot::Scope(*is_for_project));

        Some(pattern.or(scope).unwrap_or(RuleMenuSpot::Inside))
    }

    pub fn paint(&self, painter: &mut Painter, view: &RuleMenuView, hovered: Option<RuleMenuSpot>) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        painter.float(self.rect, FloatingShape::Popup);
        let (inset, padding) = (painter.scaled(INSET), painter.scaled(PAD));
        let group = |top: i32| Rect {
            left: self.rect.left + inset,
            top,
            width: self.rect.width - 2.0 * inset,
            height: scale.size(ROW),
        };
        let first_group = group(self.rect.top + scale.size(INSET) as i32);
        paint_group(painter, t(UiText::WhichFiles), first_group);
        let shown = self.patterns.0..self.patterns.1.min(view.patterns.len());
        for (index, pattern) in shown.clone().zip(&view.patterns[shown]) {
            let rect = self.pattern_rect(painter, index);
            let colors = painter.row(RowBackground {
                rect,
                mark: match view.selected == Some(index) {
                    true => RowState::Selected,
                    false => RowState::Plain,
                },
                hovered: hovered == Some(RuleMenuSpot::Pattern(index)),
                surface: Surface::Raised,
            });
            let icon_left = rect.left + padding;
            let icon_row = (icon_left, rect.top, rect.height);
            painter.icon(pattern.icon, Size::S16, icon_row, theme.muted);
            let left = icon_left + scale.icon(Size::S16) + painter.scaled(ICON_GAP);
            let line = scale.size(18.0);
            let texts_top = rect.top + (rect.height as i32 - 2 * line as i32) / 2;
            let row_of = |top| ((left, rect.right() - padding), top, line);
            let label = (Face::Body, t(pattern.label));
            painter.write_row(label, row_of(texts_top), Fit::CutEnd, theme.text);
            let text = (Face::Mono, &*pattern.pattern);
            let text_row = row_of(texts_top + line as i32);
            painter.write_row(text, text_row, Fit::CutEnd, colors.faint);
        }
        paint_separator(painter, self.rect, self.separator_top);
        let second_group = group(self.scope_top - scale.size(ROW) as i32);
        paint_group(painter, t(UiText::WhereToStoreRule), second_group);
        let (frame, segments) = self.segments(painter);
        painter.segments_frame(frame, theme.raised);
        for ((is_for_project, label), rect) in SCOPES.into_iter().zip(segments) {
            let state = match () {
                _ if view.is_for_project.unwrap_or(false) == is_for_project => SegmentState::Chosen,
                _ if view.is_for_project.is_none() => SegmentState::Disabled,
                _ if hovered == Some(RuleMenuSpot::Scope(is_for_project)) => SegmentState::Hovered,
                _ => SegmentState::Plain,
            };
            painter.segment(rect, t(label), state);
        }
        let note_top = self.scope_top + (scale.size(MENU_SCOPE) - scale.size(SEPARATOR)) as i32;
        let left = self.rect.left + inset + padding;
        let room = self.rect.width - 2.0 * (inset + padding);
        paint_note(
            painter,
            t(UiText::ThenChooseLanguage),
            (left, note_top, room),
        );
    }
}

impl Painter<'_> {
    /// Места переключателя с подписями и счётчиками `items` от угла `(left, top)`: рамка и сегменты.
    /// Вместе они не шире `max_width`.
    pub(super) fn segments_at<const N: usize>(
        &self,
        ((left, top), max_width): ((f32, i32), f32),
        items: [(&str, &str); N],
    ) -> (Rect, [Rect; N]) {
        let scale = self.style.scale;
        let (inset, gap) = (scale.size(SEGMENT_INSET), self.scaled(SEGMENT_INSET));
        let height = scale.size(SEGMENTS);
        let widths =
            items.map(|(label, count)| self.segment_width(label) + self.segment_count_width(count));
        let gaps = 2.0 * inset as f32 + gap * N.saturating_sub(1) as f32;
        let widths = narrowed(widths.to_vec(), max_width - gaps);
        let mut next_left = left + inset as f32;
        let segments = std::array::from_fn(|index| {
            let rect = Rect {
                left: next_left,
                top: top + inset as i32,
                width: widths[index],
                height: height - 2 * inset,
            };
            next_left = rect.right() + gap;

            rect
        });
        let frame = Rect {
            left,
            top,
            width: next_left - gap + inset as f32 - left,
            height,
        };

        (frame, segments)
    }

    /// Место счётчика сегмента вместе с промежутком перед ним.
    fn segment_count_width(&self, count: &str) -> f32 {
        match count {
            "" => 0.0,
            count => self.scaled(COUNT_GAP) + self.width(Face::Small, count),
        }
    }

    /// Рисует сегмент со счётчиком `count` после надписи.
    pub(super) fn counted_segment(
        &mut self,
        rect: Rect,
        (label, count): (&str, &str),
        state: SegmentState,
    ) {
        self.segment(rect, label, state);
        let left = rect.left + self.segment_width(label)
            - self.scaled(super::segments::SEGMENT_PAD)
            + self.scaled(COUNT_GAP);
        let row = ((left, rect.right()), rect.top, rect.height);
        let color = self.style.theme.dim;
        self.write_row((Face::Small, count), row, Fit::CutEnd, color);
    }
}

/// Промежуток между надписью сегмента и счётчиком.
const COUNT_GAP: f32 = 6.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    fn with_painter(check: impl FnOnce(&Painter)) {
        let fonts = Fonts::new();
        check(&Painter {
            out: &mut DrawList::default(),
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        });
    }

    const SELECT: Rect = Rect {
        left: 400.0,
        top: 500,
        width: 168.0,
        height: 28,
    };

    #[test]
    fn list_stays_inside_the_screen_on_the_roomier_side() {
        with_painter(|painter| {
            let near =
                |height, count| LanguageListLayout::near(painter, SELECT, (800.0, height), count);
            let above = near(600, 40);
            assert_eq!(above.rect.top + above.rect.height as i32, SELECT.top - 4);
            assert_eq!((above.page, above.rect.left), (RULE_ROWS, SELECT.left));
            let below = near(1200, 40);
            assert_eq!(below.rect.top, SELECT.top + SELECT.height as i32 + 4);
            assert_eq!(near(1200, 3).page, 3);
            let narrow = LanguageListLayout::near(painter, SELECT, (600.0, 1200), 40);
            assert!(narrow.rect.right() <= 600.0);
        });
    }

    #[test]
    fn rows_groups_and_the_foot_are_told_apart() {
        with_painter(|painter| {
            let language = |name: &str| {
                LanguageRow::Language(LanguageOption {
                    icon: Icon::File,
                    name: name.into(),
                    aside: String::new(),
                    is_chosen: false,
                })
            };
            let rows = [LanguageRow::Group("а".into()), language("б"), language("в")];
            let input = InputView {
                text: "",
                caret: Some(0),
                selection: None,
                preedit: None,
            };
            let view = LanguageListView {
                input,
                rows: &rows,
                selected: Some(1),
                scroll: 0.0,
                foot: LanguageListFoot::AlwaysOpenAs { is_open: false },
                has_checks: true,
            };
            let layout = LanguageListLayout::above(painter, SELECT, rows.len());
            assert_eq!(layout.rect.right(), SELECT.right());
            let spot =
                |y: i32| layout.under(painter, &view, (500.0, f64::from(layout.rect.top + y)));
            assert_eq!(spot(-1), None);
            assert_eq!(spot(20), Some(LanguageListSpot::Field));
            assert_eq!(spot(50), Some(LanguageListSpot::Inside));
            assert_eq!(spot(40 + 24 + 5), Some(LanguageListSpot::Row(1)));
            assert_eq!(spot(40 + 2 * 24 + 5), Some(LanguageListSpot::Row(2)));
            let foot = 40 + 3 * 24 + 9 + 5;
            assert_eq!(spot(foot), Some(LanguageListSpot::AlwaysOpenAs));
        });
    }
}
