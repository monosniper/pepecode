//! Окошко новой ветки и нового имени ветки: от чего отвести, имя с ошибкой под ним, флажок и
//! кнопки.

use super::{
    CHECK, FieldState, FilledButton, FilledButtonKind, GhostButton, InputView, Painter,
    field::FieldBorder, modal::wrap,
};
use crate::draw::{Face, FieldLayout, FloatingShape, Icon, Item, PixelRect, Rect, Size};

/// Размеры при масштабе 1.
const WIDTH: f32 = 520.0;
const PAD: f32 = 24.0;
const PAD_TOP: f32 = 20.0;
const PAD_BOTTOM: f32 = 16.0;
const TITLE: f32 = 24.0;
const TITLE_GAP: f32 = 8.0;
const LABEL: f32 = 106.0;
const FIELD: f32 = 28.0;
const FIELD_GAP: f32 = 12.0;
const FIELD_PAD: f32 = 12.0;
const ERROR_LINE: f32 = 16.0;
const ERROR_GAP: f32 = 4.0;
const CHECK_ROW: f32 = 24.0;
const NOTE: f32 = 20.0;
const NOTE_GAP: f32 = 8.0;
const FOOT_GAP: f32 = 16.0;
const BUTTON: f32 = 32.0;
const BUTTON_GAP: f32 = 8.0;
const GAP: f32 = 8.0;

pub struct BranchForm<'a> {
    pub title: &'a str,
    /// От чего отводят: подпись, имя и сведения справа; `None` - ветке только меняют имя.
    pub base: Option<(&'a str, &'a str, &'a str)>,
    pub name_label: &'a str,
    pub input: InputView<'a>,
    /// Почему имя не годится; пусто - годится.
    pub error: &'a str,
    /// Действие, которое исправит имя; пусто - его нет.
    pub fix: &'a str,
    /// Флажок с подписью и стоит ли он.
    pub check: Option<(&'a str, bool)>,
    pub note: &'a str,
    pub cancel: &'a str,
    pub accept: &'a str,
    pub can_accept: bool,
    pub focus: BranchFormFocus,
}

/// Часть окошка, у которой клавиши.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchFormFocus {
    Base,
    Name,
    Check,
    Cancel,
    Accept,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchFormSpot {
    Close,
    Base,
    Name,
    Fix,
    Check,
    Cancel,
    Accept,
}

/// Раскладка окошка в окне.
pub struct BranchFormLayout {
    pub rect: Rect,
    close: Rect,
    base: Option<Rect>,
    name: Rect,
    error_lines: Vec<String>,
    fix: Option<Rect>,
    check: Option<Rect>,
    note_top: i32,
    cancel: Rect,
    accept: Rect,
}

impl BranchFormLayout {
    pub fn new(painter: &Painter, form: &BranchForm, area: PixelRect) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size) as i32;
        let width = painter
            .scaled(WIDTH)
            .min(area.width as f32 - painter.scaled(16.0));
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let right = left + width - painter.scaled(PAD);
        let field_left = left + painter.scaled(PAD + LABEL);
        let field = |top: i32| Rect {
            left: field_left,
            top,
            width: (right - field_left).max(1.0),
            height: scale.size(FIELD),
        };
        // Окошко собирается сверху вниз от нуля, а потом целиком встаёт на место.
        let mut top = px(PAD_TOP);
        let close = Rect {
            left: right - painter.scaled(TITLE) + painter.scaled(4.0),
            top,
            width: painter.scaled(TITLE),
            height: scale.size(TITLE),
        };
        top += px(TITLE) + px(TITLE_GAP);
        let base = form.base.map(|_| field(top));
        if base.is_some() {
            top += px(FIELD) + px(FIELD_GAP);
        }
        let name = field(top);
        top += px(FIELD);
        let fix_width = match form.fix {
            "" => 0.0,
            fix => painter.width(Face::Strong, fix),
        };
        let fix = (fix_width > 0.0).then(|| Rect {
            left: right - fix_width,
            top: top + px(ERROR_GAP),
            width: fix_width,
            height: scale.size(NOTE),
        });
        let error_left = field_left + scale.icon(Size::S12) + painter.scaled(ERROR_GAP);
        let error_right = fix.map_or(right, |rect| rect.left - painter.scaled(GAP));
        let error_lines = match form.error {
            "" => Vec::new(),
            error => wrap(
                (painter.style, painter.fonts, Face::Caption),
                error,
                error_right - error_left,
                0.0,
            ),
        };
        if !error_lines.is_empty() {
            top += px(ERROR_GAP) + error_lines.len() as i32 * px(ERROR_LINE);
        }
        let check = form.check.map(|(label, _)| Rect {
            left: field_left,
            top: top + px(FIELD_GAP),
            width: scale.size(CHECK) as f32
                + painter.scaled(GAP)
                + painter.width(Face::Body, label),
            height: scale.size(CHECK_ROW),
        });
        if check.is_some() {
            top += px(FIELD_GAP) + px(CHECK_ROW);
        }
        let note_top = top + px(NOTE_GAP);
        if !form.note.is_empty() {
            top = note_top + px(NOTE);
        }
        top += px(FOOT_GAP);
        let button = |right: f32, label: &str, key| {
            let width = painter.solid_width(BUTTON, (None, label, key));

            Rect {
                left: right - width,
                top,
                width,
                height: scale.size(BUTTON),
            }
        };
        let accept = button(right, form.accept, Some(crate::keys::KeyAction::ListAccept));
        let cancel = button(accept.left - painter.scaled(BUTTON_GAP), form.cancel, None);
        let height = (top + px(BUTTON) + px(PAD_BOTTOM)) as usize;
        let shift = (area.height.saturating_sub(height) / 3) as i32;
        let shifted_rect = |rect: Rect| Rect {
            top: rect.top + shift,
            ..rect
        };

        BranchFormLayout {
            rect: Rect {
                left,
                top: shift,
                width,
                height,
            },
            close: shifted_rect(close),
            base: base.map(shifted_rect),
            name: shifted_rect(name),
            error_lines,
            fix: fix.map(shifted_rect),
            check: check.map(shifted_rect),
            note_top: note_top + shift,
            cancel: shifted_rect(cancel),
            accept: shifted_rect(accept),
        }
    }

    pub fn under(&self, at: (f64, f64)) -> Option<BranchFormSpot> {
        let spots = [
            (Some(self.close), BranchFormSpot::Close),
            (self.base, BranchFormSpot::Base),
            (Some(self.name), BranchFormSpot::Name),
            (self.fix, BranchFormSpot::Fix),
            (self.check, BranchFormSpot::Check),
            (Some(self.cancel), BranchFormSpot::Cancel),
            (Some(self.accept), BranchFormSpot::Accept),
        ];
        let mut spots = spots.into_iter();

        spots.find_map(|(rect, spot)| rect?.contains(at).then_some(spot))
    }

    /// Низ поля, из которого выбирают, от чего отвести ветку: там открывается список.
    pub fn base_corner(&self) -> Option<(f32, i32)> {
        self.base
            .map(|rect| (rect.left, rect.top + rect.height as i32))
    }

    pub fn name_field(&self, painter: &Painter) -> FieldLayout {
        let padding = painter.scaled(FIELD_PAD);

        FieldLayout {
            rect: self.name,
            text: (
                self.name.left + padding,
                (self.name.width - 2.0 * padding).max(1.0),
            ),
            face: Face::Mono,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        }
    }

    /// Рисует окошко и затемнение вокруг него.
    pub fn paint(&self, painter: &mut Painter, form: &BranchForm, hovered: Option<BranchFormSpot>) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        painter.out.push(Item::Scrim(None));
        painter.float(self.rect, FloatingShape::Dialog);
        let left = self.rect.left + painter.scaled(PAD);
        let is_hovered = |spot| hovered == Some(spot);
        let title_top = scale.centered(Face::Dialog, self.close.top, self.close.height);
        painter.write(Face::Dialog, form.title, (left, title_top), theme.text);
        let ghost = GhostButton {
            rect: self.close,
            radius: 4.0,
            surface: theme.raised,
            hovered: is_hovered(BranchFormSpot::Close),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.dim), ghost);
        if let Some((rect, base)) = self.base.zip(form.base) {
            let at = (left, scale.centered(Face::Body, rect.top, rect.height));
            painter.write(Face::Body, base.0, at, theme.text);
            let has_focus = form.focus == BranchFormFocus::Base;
            self.paint_base(
                painter,
                (rect, base.1, base.2),
                (has_focus, is_hovered(BranchFormSpot::Base)),
            );
        }
        let name = self.name;
        let at = (left, scale.centered(Face::Body, name.top, name.height));
        painter.write(Face::Body, form.name_label, at, theme.text);
        let state = FieldState {
            focus: form.focus == BranchFormFocus::Name,
            hovered: is_hovered(BranchFormSpot::Name),
            is_error: !form.error.is_empty(),
        };
        let field = self.name_field(painter);
        painter.field(field, form.input, state);
        self.paint_error(painter, form, is_hovered(BranchFormSpot::Fix));
        if let Some((rect, (label, is_on))) = self.check.zip(form.check) {
            let side = scale.size(CHECK);
            let place = (rect.left, rect.top + (rect.height - side) as i32 / 2);
            if form.focus == BranchFormFocus::Check {
                let ring = Rect {
                    left: place.0,
                    top: place.1,
                    width: side as f32,
                    height: side,
                };
                painter.focus_ring(ring, painter.scaled(4.0), theme.raised);
            }
            let state = (is_on, is_hovered(BranchFormSpot::Check));
            painter.check_box(place, state, theme.raised);
            let at = (
                rect.left + side as f32 + painter.scaled(GAP),
                scale.centered(Face::Body, rect.top, rect.height),
            );
            painter.write(Face::Body, label, at, theme.text);
        }
        let at = (
            self.name.left,
            scale.centered(Face::Caption, self.note_top, scale.size(NOTE)),
        );
        painter.write(Face::Caption, form.note, at, theme.dim);
        painter.solid(FilledButton {
            rect: self.cancel,
            kind: FilledButtonKind::Secondary,
            surface: theme.raised,
            hovered: is_hovered(BranchFormSpot::Cancel),
            disabled: false,
            focus: form.focus == BranchFormFocus::Cancel,
            icon: None,
            label: form.cancel,
            key: None,
        });
        painter.solid(FilledButton {
            rect: self.accept,
            kind: FilledButtonKind::Primary,
            surface: theme.raised,
            hovered: is_hovered(BranchFormSpot::Accept),
            disabled: !form.can_accept,
            focus: form.focus == BranchFormFocus::Accept,
            icon: None,
            label: form.accept,
            key: Some(crate::keys::KeyAction::ListAccept),
        });
    }

    fn paint_base(
        &self,
        painter: &mut Painter,
        (rect, name, note): (Rect, &str, &str),
        (focus, hovered): (bool, bool),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let frame = FieldBorder {
            radius: 6.0,
            surface_color: theme.raised,
        };
        let state = FieldState {
            focus,
            hovered,
            is_error: false,
        };
        painter.field_frame(rect, frame, state);
        let row = |left: f32| (left, rect.top, rect.height);
        let left = rect.left + painter.scaled(FIELD_PAD);
        painter.icon(Icon::Branch, Size::S16, row(left), theme.muted);
        let text_left = left + scale.icon(Size::S16) + painter.scaled(GAP);
        let arrow_left = rect.right() - painter.scaled(GAP) - scale.icon(Size::S16);
        painter.icon(Icon::ChevronDown, Size::S16, row(arrow_left), theme.muted);
        let note_right = arrow_left - painter.scaled(ERROR_GAP);
        let place = (note_right, rect.top, rect.height);
        let note_left = painter.row_aside((Face::Caption, note), place, theme.dim);
        let room = note_left - painter.scaled(GAP) - text_left;
        let name = painter.fonts.fit(Face::Mono, name, room, scale);
        let at = (text_left, scale.centered(Face::Mono, rect.top, rect.height));
        painter.out.text(&name, at, theme.text);
    }

    fn paint_error(&self, painter: &mut Painter, form: &BranchForm, is_fix_hovered: bool) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let first_top = self.name.top + (self.name.height + scale.size(ERROR_GAP)) as i32;
        let line_height = scale.size(ERROR_LINE);
        if !self.error_lines.is_empty() {
            let icon_row = (self.name.left, first_top, line_height);
            painter.icon(Icon::Error, Size::S12, icon_row, theme.error);
        }
        let left = self.name.left + scale.icon(Size::S12) + painter.scaled(ERROR_GAP);
        for (index, line) in self.error_lines.iter().enumerate() {
            let top = first_top + (index * line_height) as i32;
            let at = (left, scale.centered(Face::Caption, top, line_height));
            painter.write(Face::Caption, line.trim_end(), at, theme.error);
        }
        if let Some(rect) = self.fix {
            let color = if is_fix_hovered {
                theme.text
            } else {
                theme.muted
            };
            let at = (
                rect.left,
                scale.centered(Face::Strong, rect.top, rect.height),
            );
            painter.write(Face::Strong, form.fix, at, color);
            let bottom = rect.top + rect.height as i32 - 1;
            (painter.out).fill((rect.left, rect.right()), bottom, scale.size(1.0), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    fn form<'a>(error: &'a str, fix: &'a str) -> BranchForm<'a> {
        BranchForm {
            title: "Новая ветка",
            base: Some(("От", "main", "")),
            name_label: "Имя",
            input: InputView {
                text: "a b",
                caret: Some(3),
                selection: None,
                preedit: None,
            },
            error,
            fix,
            check: Some(("Переключиться на неё", true)),
            note: "файлы останутся",
            cancel: "Отменить",
            accept: "Создать",
            can_accept: error.is_empty(),
            focus: BranchFormFocus::Name,
        }
    }

    #[test]
    fn error_moves_the_parts_below_it_and_none_overlap() {
        let fonts = Fonts::new();
        let painter = Painter {
            out: &mut DrawList::default(),
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let area = PixelRect {
            left: 0,
            top: 0,
            width: 1000,
            height: 800,
        };
        let layout_without_error = BranchFormLayout::new(&painter, &form("", ""), area);
        let long_error = "Пробел в имени ветки недопустим - заменить его на дефис прямо сейчас?";
        let layout_with_error =
            BranchFormLayout::new(&painter, &form(long_error, "Заменить"), area);
        assert!(layout_with_error.rect.height > layout_without_error.rect.height);
        assert_eq!(layout_with_error.error_lines.len(), 2);
        let parts = [
            layout_with_error.close,
            layout_with_error.base.unwrap(),
            layout_with_error.name,
            layout_with_error.fix.unwrap(),
            layout_with_error.check.unwrap(),
            layout_with_error.accept,
        ];
        for pair in parts.windows(2) {
            assert!(pair[0].top + pair[0].height as i32 <= pair[1].top + 1);
        }
        let middle = |rect: Rect| {
            let x = rect.left + rect.width / 2.0;

            (f64::from(x), f64::from(rect.top) + 5.0)
        };
        assert_eq!(
            layout_with_error.under(middle(layout_with_error.fix.unwrap())),
            Some(BranchFormSpot::Fix)
        );
        assert_eq!(
            layout_with_error.under(middle(layout_with_error.accept)),
            Some(BranchFormSpot::Accept)
        );
        assert_eq!(
            layout_with_error.under(middle(layout_with_error.cancel)),
            Some(BranchFormSpot::Cancel)
        );
        assert_eq!(layout_without_error.fix, None);
    }
}
