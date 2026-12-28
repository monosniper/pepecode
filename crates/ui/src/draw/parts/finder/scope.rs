//! Строка параметров поиска по проекту: весь проект или директория, вложенные, маска файла. И плашка
//! у счётчика, которая говорит, что поиск сужен.

use super::super::{
    FieldState, GhostButton, Painter,
    button::CHECK,
    field::FieldBorder,
    segments::{SEGMENT_INSET, SegmentState},
};
use crate::{
    draw::{
        FILL_ACTIVE, FILL_HOVER, Face, FieldLayout, HAIRLINE_ALPHA, Icon, InputView, Rect, Size,
        canvas::blend,
    },
    keys::KeyAction,
    text::{UiText, t},
};

/// Маска в пустом поле.
const MASK_EXAMPLE: &str = "*.php";

/// Номера полей директории и маски среди полей окошка: до них идут искомое и замена.
pub const DIRECTORY_FIELD: usize = 2;
pub const MASK_FIELD: usize = 3;

/// На что можно нажать, кроме полей.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeSpot {
    /// Сегменты "Весь проект" и "Директория".
    Project,
    Directory,
    /// Кнопка дерева директорий в поле.
    DirectoryTree,
    /// Флажок "с вложенными".
    Nested,
    /// Флажок "Маска файла".
    Mask,
    /// Стрелка недавних масок в поле.
    RecentMasks,
    /// Плашка у счётчика.
    Reset,
    /// Строка списка под полем.
    Row(usize),
    /// Стрелка строки дерева директорий.
    RowArrow(usize),
}

impl ScopeSpot {
    /// Название и действие для подсказки; у частей с полной надписью (`has_label`) её нет.
    pub fn tip(self, has_label: bool) -> Option<(&'static str, Option<KeyAction>)> {
        let act = |action: KeyAction| Some((action.name(), Some(action)));
        match self {
            ScopeSpot::Directory => act(KeyAction::FindDirectory),
            ScopeSpot::Mask => act(KeyAction::FindMask),
            ScopeSpot::DirectoryTree => Some((t(UiText::ChooseInProjectTree), None)),
            ScopeSpot::RecentMasks => Some((t(UiText::RecentMasks), None)),
            ScopeSpot::Reset => Some((t(UiText::ResetScope), None)),
            ScopeSpot::Nested if !has_label => Some((t(UiText::WithNested), None)),
            ScopeSpot::Project | ScopeSpot::Nested | ScopeSpot::Row(_) | ScopeSpot::RowArrow(_) => {
                None
            }
        }
    }
}

/// Что показывают строка параметров и плашка.
#[derive(Clone, Copy)]
pub struct ScopeView<'a> {
    /// Поле директории; `None` - ищут во всём проекте.
    pub directory: Option<InputView<'a>>,
    /// Такой директории в проекте нет.
    pub is_directory_wrong: bool,
    pub is_nested: bool,
    pub mask: InputView<'a>,
    pub is_masked: bool,
    pub is_mask_wrong: bool,
    /// Номер поля с фокусом: `DIRECTORY_FIELD` или `MASK_FIELD`.
    pub focus: Option<usize>,
}

/// Поле с кнопкой у правого края.
#[derive(Clone, Copy)]
struct ButtonField {
    field: FieldLayout,
    button: Rect,
}

/// Раскладка строки параметров.
pub(super) struct ScopeLayout {
    row: Rect,
    segments: [Rect; 2],
    directory: Option<(ButtonField, Rect)>,
    divider: f32,
    mask_check: Rect,
    mask: ButtonField,
}

impl ScopeLayout {
    /// Раскладывает строку `row`. Если места мало, поля сужаются, затем пропадают надписи флажков:
    /// сначала у маски, которую видно и по значку в поле. Что не поместилось и так, не показано.
    pub(super) fn new(painter: &Painter, row: Rect, has_directory: bool) -> Self {
        let scale = painter.style.scale;
        let (gap, inset) = (painter.scaled(GAP), painter.scaled(SEGMENT_INSET));
        let labels = [t(UiText::WholeProject), t(UiText::InDirectory)];
        let widths = labels.map(|label| painter.segment_width(label));
        let segment = |left: f32, width: f32| Rect {
            left,
            top: row.top + inset as i32,
            width,
            height: row.height - 2 * inset as usize,
        };
        let first = segment(row.left + inset, widths[0]);
        let second = segment(first.right() + inset, widths[1]);
        let controls_left = second.right() + inset + gap;

        let bare_check = scale.size(CHECK) as f32;
        let check_width = |label| bare_check + gap + painter.width(Face::Caption, label);
        let (nested_width, mask_width) = (
            check_width(t(UiText::WithNested)),
            check_width(t(UiText::FileMask)),
        );
        let divider_room = scale.size(1.0) as f32 + 2.0 * painter.scaled(DIVIDER_MARGIN) + gap;
        let directory_room = |nested_width: f32| match has_directory {
            true => nested_width + 2.0 * gap,
            false => 0.0,
        };
        let field_widths = [
            painter.scaled(if has_directory { DIRECTORY_WIDTH } else { 0.0 }),
            painter.scaled(MASK_WIDTH),
        ];
        let room = row.right() - controls_left - divider_room - gap;
        // Какую долю своей ширины получают поля при таких флажках.
        let share = |(nested_width, mask_width): (f32, f32)| {
            let checks_width = directory_room(nested_width) + mask_width;

            ((room - checks_width) / (field_widths[0] + field_widths[1])).min(1.0)
        };
        let variants = [
            (nested_width, mask_width),
            (nested_width, bare_check),
            (bare_check, bare_check),
        ];
        let is_roomy = |checks: &&(f32, f32)| share(**checks) >= MIN_SHARE;
        let checks = (variants.iter().find(is_roomy)).unwrap_or(&variants[2]);
        let share = share(*checks).max(MIN_FIELD_SHARE);
        let check = |left: f32, width: f32| Rect { left, width, ..row };
        let field = |left: f32, width: f32, text_offset: f32| {
            let button_side = scale.size(BUTTON);
            let rect = Rect { left, width, ..row };
            let button = Rect {
                left: rect.right() - painter.scaled(2.0) - button_side as f32,
                top: row.top + (row.height as i32 - button_side as i32) / 2,
                width: button_side as f32,
                height: button_side,
            };
            let text_left = left + text_offset;
            let text_width = (button.left - painter.scaled(TEXT_GAP) - text_left).max(0.0);

            ButtonField {
                field: FieldLayout {
                    rect,
                    text: (text_left, text_width),
                    face: Face::Mono,
                    frame: Some(FieldBorder {
                        radius: 6.0,
                        surface_color: painter.style.theme.raised,
                    }),
                },
                button,
            }
        };
        let mut left = controls_left;
        let directory = has_directory.then(|| {
            let field = field(left, field_widths[0] * share, painter.scaled(FIELD_PAD));
            let nested = check(field.field.rect.right() + gap, checks.0);
            left = nested.right() + gap;

            (field, nested)
        });
        let divider = left + painter.scaled(DIVIDER_MARGIN);
        let mask_check = check(left + divider_room, checks.1);
        let icon_room = scale.icon(Size::S16) + painter.scaled(TEXT_GAP);
        let mask = field(
            mask_check.right() + gap,
            field_widths[1] * share,
            painter.scaled(FIELD_PAD) + icon_room,
        );

        ScopeLayout {
            row,
            segments: [first, second],
            directory,
            divider,
            mask_check,
            mask,
        }
    }

    /// Поле `id`: `DIRECTORY_FIELD` или `MASK_FIELD`.
    pub(super) fn field(&self, id: usize) -> Option<FieldLayout> {
        match id {
            DIRECTORY_FIELD => self.directory.map(|(directory, _)| directory.field),
            _ => Some(self.mask.field),
        }
    }

    fn is_shown(&self, rect: Rect) -> bool {
        rect.right() <= self.row.right() + 0.5
    }

    /// Части строки: место в окошке и номер поля или то, на что нажимают. Кнопка поля стоит раньше
    /// него самого.
    pub(super) fn parts(&self) -> impl Iterator<Item = (Rect, Result<usize, ScopeSpot>)> {
        let [project, directory] = self.segments;
        let directory_parts = self.directory.map(|(field, nested)| {
            [
                (field.button, Err(ScopeSpot::DirectoryTree)),
                (field.field.rect, Ok(DIRECTORY_FIELD)),
                (nested, Err(ScopeSpot::Nested)),
            ]
        });
        let parts = [
            (project, Err(ScopeSpot::Project)),
            (directory, Err(ScopeSpot::Directory)),
            (self.mask_check, Err(ScopeSpot::Mask)),
            (self.mask.button, Err(ScopeSpot::RecentMasks)),
            (self.mask.field.rect, Ok(MASK_FIELD)),
        ];

        (directory_parts.into_iter().flatten().chain(parts))
            .filter(|(rect, _)| self.is_shown(*rect))
    }

    /// `hovered` - то же, что в `parts`.
    pub(super) fn paint(
        &self,
        painter: &mut Painter,
        view: &ScopeView,
        hovered: Option<Result<usize, ScopeSpot>>,
    ) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let [project, directory] = self.segments;
        let inset = painter.scaled(SEGMENT_INSET);
        let frame = Rect {
            left: project.left - inset,
            width: directory.right() - project.left + 2.0 * inset,
            ..self.row
        };
        painter.segments_frame(frame, theme.raised);
        let state = |spot, is_chosen| match () {
            () if is_chosen => SegmentState::Chosen,
            () if hovered == Some(Err(spot)) => SegmentState::Hovered,
            () => SegmentState::Plain,
        };
        let is_directory = view.directory.is_some();
        let project_state = state(ScopeSpot::Project, !is_directory);
        painter.segment(project, t(UiText::WholeProject), project_state);
        let directory_state = state(ScopeSpot::Directory, is_directory);
        painter.segment(directory, t(UiText::InDirectory), directory_state);

        let shown_directory = (self.directory).filter(|(field, _)| self.is_shown(field.field.rect));
        if let Some(((field, nested), input)) = shown_directory.zip(view.directory) {
            let field_state = FieldState {
                focus: view.focus == Some(DIRECTORY_FIELD),
                hovered: hovered == Some(Ok(DIRECTORY_FIELD)),
                is_error: view.is_directory_wrong,
            };
            painter.field(field.field, input, field_state);
            let is_hovered = hovered == Some(Err(ScopeSpot::DirectoryTree));
            painter.field_button(field.button, Icon::FolderOpen, is_hovered);
            let is_hovered = hovered == Some(Err(ScopeSpot::Nested));
            if self.is_shown(nested) {
                let state = (view.is_nested, is_hovered);
                painter.labeled_check(nested, t(UiText::WithNested), state);
            }
        }
        if !self.is_shown(self.mask_check) {
            return;
        }
        let border = scale.size(1.0);
        let margin = scale.size(DIVIDER_INSET);
        let border_color = painter.raised_hair();
        painter.out.fill(
            (self.divider, self.divider + border as f32),
            self.row.top + margin as i32,
            self.row.height - 2 * margin,
            border_color,
        );
        let is_hovered = hovered == Some(Err(ScopeSpot::Mask));
        painter.labeled_check(
            self.mask_check,
            t(UiText::FileMask),
            (view.is_masked, is_hovered),
        );
        if self.is_shown(self.mask.field.rect) {
            self.paint_mask(painter, view, hovered);
        }
    }

    fn paint_mask(
        &self,
        painter: &mut Painter,
        view: &ScopeView,
        hovered: Option<Result<usize, ScopeSpot>>,
    ) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let ButtonField { field, button } = self.mask;
        let rect = field.rect;
        let icon_place = (rect.left + painter.scaled(FIELD_PAD), rect.top, rect.height);
        let text_top = scale.centered(field.face, rect.top, rect.height);
        if !view.is_masked {
            painter.bordered_rect(
                (rect.left, rect.right()),
                (rect.top, rect.height),
                (painter.scaled(6.0), scale.size(1.0) as f32),
                (painter.raised_hair(), painter.raised_hover()),
            );
            let text = if view.mask.text.is_empty() {
                MASK_EXAMPLE
            } else {
                view.mask.text
            };
            let text = painter.fonts.fit(field.face, text, field.text.1, scale);
            painter
                .out
                .text(&text, (field.text.0, text_top), theme.disabled);
            painter.icon(Icon::Filter, Size::S16, icon_place, theme.disabled);
            let icon_left = button.left + (button.width - scale.icon(Size::S16)) / 2.0;
            let icon_place = (icon_left, button.top, button.height);
            painter.icon(Icon::ChevronDown, Size::S16, icon_place, theme.disabled);
            return;
        }
        let field_state = FieldState {
            focus: view.focus == Some(MASK_FIELD),
            hovered: hovered == Some(Ok(MASK_FIELD)),
            is_error: view.is_mask_wrong,
        };
        painter.field(field, view.mask, field_state);
        if view.mask.text.is_empty() {
            let text = painter
                .fonts
                .fit(field.face, MASK_EXAMPLE, field.text.1, scale);
            painter.out.text(&text, (field.text.0, text_top), theme.dim);
        }
        painter.icon(Icon::Filter, Size::S16, icon_place, theme.dim);
        let is_hovered = hovered == Some(Err(ScopeSpot::RecentMasks));
        painter.field_button(button, Icon::ChevronDown, is_hovered);
    }
}

impl Painter<'_> {
    fn field_button(&mut self, rect: Rect, icon: Icon, hovered: bool) {
        let theme = &self.style.theme;
        let ghost = GhostButton {
            rect,
            radius: 4.0,
            surface: theme.inset,
            hovered,
            is_on: false,
            disabled: false,
        };
        self.icon_button((icon, theme.dim), ghost);
    }

    /// Рисует флажок у левого края `rect` и его надпись, если для неё есть место.
    fn labeled_check(&mut self, rect: Rect, label: &str, (is_checked, hovered): (bool, bool)) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let side = scale.size(CHECK);
        let top = rect.top + (rect.height as i32 - side as i32) / 2;
        self.check_box((rect.left, top), (is_checked, hovered), theme.inset);
        if rect.width > side as f32 {
            let label_left = rect.left + side as f32 + self.scaled(GAP);
            let label_top = scale.centered(Face::Caption, rect.top, rect.height);
            self.write(Face::Caption, label, (label_left, label_top), theme.text);
        }
    }

    /// Ширина плашки с надписью `text`; доля точки округляется вверх, чтобы надпись не обрезалась.
    pub(super) fn pill_width(&self, text: &str) -> f32 {
        (self.width(Face::Small, text) + 1.0).ceil()
            + self.scaled(PILL_PAD + TEXT_GAP + PILL_RIGHT)
            + self.style.scale.icon(Size::S12)
    }

    /// Рисует плашку `rect` с крестиком в поле запроса.
    pub(super) fn pill(&mut self, rect: Rect, text: &str, hovered: bool) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let on_field = |alpha| blend(theme.inset, theme.text, alpha);
        let fill = on_field(if hovered { FILL_ACTIVE } else { FILL_HOVER });
        self.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (rect.height as f32 / 2.0, scale.size(1.0) as f32),
            (on_field(HAIRLINE_ALPHA), fill),
        );
        let icon_left = rect.right() - self.scaled(PILL_RIGHT) - scale.icon(Size::S12);
        let text_left = rect.left + self.scaled(PILL_PAD);
        let max_width = icon_left - self.scaled(TEXT_GAP) - text_left;
        let text = self.fonts.fit(Face::Small, text, max_width, scale);
        let text_top = scale.centered(Face::Small, rect.top, rect.height);
        self.out.text(&text, (text_left, text_top), theme.text);
        let icon_color = if hovered { theme.text } else { theme.dim };
        let icon_place = (icon_left, rect.top, rect.height);
        self.icon(Icon::X, Size::S12, icon_place, icon_color);
    }
}

/// Размеры при масштабе 1 (`ps-opts`): высота строки, промежуток между частями, ширина полей, поле
/// текста слева, промежуток между текстом и значком, кнопка в поле,
/// отступы черты по бокам и от краёв строки.
pub(crate) const SCOPE_ROW: f32 = 28.0;
const GAP: f32 = 8.0;
const DIRECTORY_WIDTH: f32 = 200.0;
const MASK_WIDTH: f32 = 168.0;
/// Меньшей доли своей ширины поля не получают, пока можно убрать надпись флажка, и вовсе.
const MIN_SHARE: f32 = 0.6;
const MIN_FIELD_SHARE: f32 = 0.45;
const FIELD_PAD: f32 = 12.0;
const TEXT_GAP: f32 = 6.0;
const BUTTON: f32 = 24.0;
const DIVIDER_MARGIN: f32 = 2.0;
const DIVIDER_INSET: f32 = 6.0;
/// Плашка (`pc-pill`): высота, поле до надписи и поле после крестика.
pub(super) const PILL: f32 = 24.0;
const PILL_PAD: f32 = 6.0;
const PILL_RIGHT: f32 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    fn with_layout(width: f32, has_directory: bool, check: impl FnOnce(&ScopeLayout)) {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let row = Rect {
            left: 12.0,
            top: 10,
            width,
            height: SCOPE_ROW as usize,
        };
        check(&ScopeLayout::new(&painter, row, has_directory));
    }

    /// Части не заходят друг на друга и, пока место есть, стоят внутри строки.
    #[test]
    fn parts_fit_the_row_and_do_not_overlap() {
        for (width, has_directory) in [(1136.0, true), (906.0, true), (622.0, true), (300.0, true)]
        {
            with_layout(width, has_directory, |layout| {
                let mut rects: Vec<Rect> = (layout.parts())
                    .filter(|(_, part)| {
                        let buttons = [ScopeSpot::DirectoryTree, ScopeSpot::RecentMasks];

                        !buttons.map(Err).contains(part)
                    })
                    .map(|(rect, _)| rect)
                    .collect();
                rects.sort_by(|a, b| a.left.total_cmp(&b.left));
                for pair in rects.windows(2) {
                    assert!(pair[0].right() <= pair[1].left, "{width}: {rects:?}");
                }
                let right = rects.last().unwrap().right();
                assert!(right <= 12.0 + width + 0.5, "{width}: {right}");
            });
        }
    }

    #[test]
    fn wide_row_keeps_the_fields_whole_and_a_narrow_one_drops_labels() {
        with_layout(1136.0, true, |layout| {
            let widths =
                [DIRECTORY_FIELD, MASK_FIELD].map(|id| layout.field(id).unwrap().rect.width);
            assert_eq!(widths, [DIRECTORY_WIDTH, MASK_WIDTH]);
            assert!(layout.mask_check.width > CHECK);
        });
        // Первой пропадает надпись маски: у её поля есть значок.
        with_layout(622.0, true, |layout| {
            assert_eq!(layout.mask_check.width, CHECK);
            assert!(layout.directory.unwrap().1.width > CHECK);
        });
        with_layout(500.0, true, |layout| {
            assert_eq!(layout.mask_check.width, CHECK)
        });
        with_layout(1136.0, false, |layout| {
            assert!(layout.field(DIRECTORY_FIELD).is_none())
        });
    }
}
