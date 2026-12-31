//! Окошко новой ветки и нового имени ветки: от чего отвести, имя с ошибкой под ним, флажок и
//! кнопки.

use super::{
    CHECK, FieldState, FilledButton, FilledButtonKind, GhostButton, InputView, Painter,
    button::narrowed,
    field::FieldBorder,
    window_body::{WINDOW_MARGIN, WindowBody},
};
use crate::draw::{
    Face, FieldLayout, Fit, FloatingShape, Icon, Item, Label, Paragraph, PixelRect, Rect, Row, Size,
};

/// Размеры при масштабе 1.
const WIDTH: f32 = 520.0;
const PAD: f32 = 24.0;
const PAD_TOP: f32 = 20.0;
const PAD_BOTTOM: f32 = 16.0;
const TITLE: f32 = 24.0;
const TITLE_GAP: f32 = 8.0;
const LABEL: f32 = 106.0;
/// Большей доли ряда подпись не занимает и в узком окошке.
const LABEL_SHARE: f32 = 0.4;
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
    /// На сколько пикселей прокручено тело.
    pub scroll_top: f32,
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

/// Раскладка окошка в окне. Места частей тела отсчитаны от угла его содержимого.
pub struct BranchFormLayout {
    pub rect: Rect,
    close: Rect,
    pub body: WindowBody,
    base: Option<Rect>,
    name: Rect,
    /// Ошибка под именем.
    error: Option<Label>,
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
        let content_right = width - painter.scaled(PAD);
        let label_width = painter
            .scaled(LABEL)
            .min(LABEL_SHARE * (content_right - painter.scaled(PAD)));
        let field_left = painter.scaled(PAD) + label_width;
        let field = |top: i32| Rect {
            left: field_left,
            top,
            width: (content_right - field_left).max(1.0),
            height: scale.size(FIELD),
        };
        // Тело собирается сверху вниз от нуля, а потом целиком встаёт на место.
        let mut top = px(TITLE_GAP);
        let base = form.base.map(|_| field(top));
        if base.is_some() {
            top += px(FIELD) + px(FIELD_GAP);
        }
        let name = field(top);
        top += px(FIELD);
        let fix_width = match form.fix {
            "" => 0.0,
            fix => (painter.width(Face::Strong, fix)).min(content_right - field_left),
        };
        let fix = (fix_width > 0.0).then(|| Rect {
            left: content_right - fix_width,
            top: top + px(ERROR_GAP),
            width: fix_width,
            height: scale.size(NOTE),
        });
        let error_left = field_left + scale.icon(Size::S12) + painter.scaled(ERROR_GAP);
        let error_right = fix.map_or(content_right, |rect| rect.left - painter.scaled(GAP));
        let error = (!form.error.is_empty()).then(|| {
            let frame = Rect {
                left: error_left,
                top: top + px(ERROR_GAP),
                width: error_right - error_left,
                height: usize::MAX,
            };
            let runs = [(Face::Caption, form.error)];
            let paragraph = Paragraph::new(&runs).with_row_height(scale.size(ERROR_LINE));
            let error = (painter.fonts).paragraph(paragraph, frame, Fit::Wrap, scale);

            error.in_own_height()
        });
        if let Some(error) = &error {
            top += px(ERROR_GAP) + error.height() as i32;
        }
        let check = form.check.map(|(label, _)| Rect {
            left: field_left,
            top: top + px(FIELD_GAP),
            width: (scale.size(CHECK) as f32
                + painter.scaled(GAP)
                + painter.width(Face::Body, label))
            .min(content_right - field_left),
            height: scale.size(CHECK_ROW),
        });
        if check.is_some() {
            top += px(FIELD_GAP) + px(CHECK_ROW);
        }
        let note_top = top + px(NOTE_GAP);
        if !form.note.is_empty() {
            top = note_top + px(NOTE);
        }
        let head_height = scale.size(PAD_TOP + TITLE);
        let foot_height = scale.size(FOOT_GAP + BUTTON + PAD_BOTTOM);
        let max_height = area.height.saturating_sub(2 * scale.size(WINDOW_MARGIN));
        let max_body = max_height.saturating_sub(head_height + foot_height);
        let body = WindowBody::new(
            top as usize,
            max_body.max(scale.size(FIELD)),
            form.scroll_top,
        );
        let height = head_height + body.page() as usize + foot_height;
        let rect = Rect {
            left,
            top: (area.height.saturating_sub(height) / 3) as i32,
            width,
            height,
        };
        let right = rect.right() - painter.scaled(PAD);
        let accept_key = Some(crate::keys::KeyAction::ListAccept);
        let gap = painter.scaled(BUTTON_GAP);
        let widths = narrowed(
            vec![
                painter.solid_width(BUTTON, (None, form.cancel, None)),
                painter.solid_width(BUTTON, (None, form.accept, accept_key)),
            ],
            width - painter.scaled(2.0 * PAD) - gap,
        );
        let button = |right: f32, width: f32| Rect {
            left: right - width,
            top: rect.top + height as i32 - px(PAD_BOTTOM) - px(BUTTON),
            width,
            height: scale.size(BUTTON),
        };
        let accept = button(right, widths[1]);

        BranchFormLayout {
            rect,
            close: Rect {
                left: right - painter.scaled(TITLE - 4.0),
                top: rect.top + px(PAD_TOP),
                width: painter.scaled(TITLE),
                height: scale.size(TITLE),
            },
            body: body.placed(rect, rect.top + head_height as i32),
            base,
            name,
            error,
            fix,
            check,
            note_top,
            cancel: button(accept.left - gap, widths[0]),
            accept,
        }
    }

    pub fn under(&self, at: (f64, f64)) -> Option<BranchFormSpot> {
        let spots = [
            (self.close, BranchFormSpot::Close),
            (self.cancel, BranchFormSpot::Cancel),
            (self.accept, BranchFormSpot::Accept),
        ];
        let is_under = |(rect, _): &(Rect, BranchFormSpot)| rect.contains(at);
        if let Some((_, spot)) = spots.into_iter().find(is_under) {
            return Some(spot);
        }
        let at = self.body.point_inside(at)?;
        let spots = [
            (self.base, BranchFormSpot::Base),
            (Some(self.name), BranchFormSpot::Name),
            (self.fix, BranchFormSpot::Fix),
            (self.check, BranchFormSpot::Check),
        ];
        let mut spots = spots.into_iter();

        spots.find_map(|(rect, spot)| rect?.contains(at).then_some(spot))
    }

    /// Верх и низ части тела, у которой клавиши, от верха его содержимого; у кнопок его нет.
    pub fn focus_span(&self, focus: BranchFormFocus) -> Option<(f32, f32)> {
        let rect = match focus {
            BranchFormFocus::Base => self.base?,
            BranchFormFocus::Name => self.name,
            BranchFormFocus::Check => self.check?,
            BranchFormFocus::Cancel | BranchFormFocus::Accept => return None,
        };

        Some((rect.top as f32, (rect.top + rect.height as i32) as f32))
    }

    /// Низ поля, из которого выбирают, от чего отвести ветку: там открывается список.
    pub fn base_corner(&self) -> Option<(f32, i32)> {
        let rect = self.body.in_window(self.base?);

        Some((rect.left, rect.top + rect.height as i32))
    }

    /// Поле имени в окне.
    pub fn name_field(&self, painter: &Painter) -> FieldLayout {
        Self::field(painter, self.body.in_window(self.name))
    }

    fn field(painter: &Painter, rect: Rect) -> FieldLayout {
        let padding = painter.scaled(FIELD_PAD);

        FieldLayout {
            rect,
            text: (rect.left + padding, (rect.width - 2.0 * padding).max(1.0)),
            face: Face::Mono,
            frame: Some(FieldBorder {
                radius: 6.0,
                surface_color: painter.style.theme.raised,
            }),
        }
    }

    /// Рисует окошко и затемнение вокруг него.
    pub fn paint(&self, painter: &mut Painter, form: &BranchForm, hovered: Option<BranchFormSpot>) {
        let theme = painter.style.theme;
        painter.out.push(Item::Scrim(None));
        painter.float(self.rect, FloatingShape::Dialog);
        let left = self.rect.left + painter.scaled(PAD);
        let is_hovered = |spot| hovered == Some(spot);
        let title_edges = (left, self.close.left - painter.scaled(GAP));
        let row = (title_edges, self.close.top, self.close.height);
        painter.write_row((Face::Dialog, form.title), row, Fit::CutEnd, theme.text);
        let ghost = GhostButton {
            rect: self.close,
            radius: 4.0,
            surface: theme.raised,
            hovered: is_hovered(BranchFormSpot::Close),
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.dim), ghost);
        self.body.paint(painter, |painter, corner| {
            self.paint_body(painter, form, corner, hovered);
        });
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

    /// Рисует части тела, угол которого стоит в точке `corner`.
    fn paint_body(
        &self,
        painter: &mut Painter,
        form: &BranchForm,
        corner: (f32, i32),
        hovered: Option<BranchFormSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let is_hovered = |spot| hovered == Some(spot);
        let shown = |rect: Rect| {
            let place = Rect {
                left: corner.0 + rect.left,
                top: corner.1 + rect.top,
                ..rect
            };

            self.body.is_shown((rect.top, rect.height)).then_some(place)
        };
        let label_row = |painter: &Painter, rect: Rect| -> Row {
            let edges = (
                corner.0 + painter.scaled(PAD),
                rect.left - painter.scaled(GAP),
            );

            (edges, rect.top, rect.height)
        };
        if let Some((rect, base)) = self.base.and_then(shown).zip(form.base) {
            let row = label_row(painter, rect);
            painter.write_row((Face::Body, base.0), row, Fit::CutEnd, theme.text);
            let has_focus = form.focus == BranchFormFocus::Base;
            self.paint_base(
                painter,
                (rect, base.1, base.2),
                (has_focus, is_hovered(BranchFormSpot::Base)),
            );
        }
        if let Some(rect) = shown(self.name) {
            let row = label_row(painter, rect);
            painter.write_row((Face::Body, form.name_label), row, Fit::CutEnd, theme.text);
            let state = FieldState {
                focus: form.focus == BranchFormFocus::Name,
                hovered: is_hovered(BranchFormSpot::Name),
                is_error: !form.error.is_empty(),
            };
            painter.field(Self::field(painter, rect), form.input, state);
        }
        self.paint_error(painter, form, corner, is_hovered(BranchFormSpot::Fix));
        if let Some((rect, (label, is_on))) = self.check.and_then(shown).zip(form.check) {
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
            let text_left = rect.left + side as f32 + painter.scaled(GAP);
            let row = ((text_left, rect.right()), rect.top, rect.height);
            painter.write_row((Face::Body, label), row, Fit::CutEnd, theme.text);
        }
        let note = Rect {
            top: self.note_top,
            height: scale.size(NOTE),
            ..self.name
        };
        if let Some(rect) = shown(note).filter(|_| !form.note.is_empty()) {
            let row = ((rect.left, rect.right()), rect.top, rect.height);
            painter.write_row((Face::Caption, form.note), row, Fit::CutEnd, theme.dim);
        }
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
        let row = ((text_left, note_right), rect.top, rect.height);
        let note_left = painter.row_aside((Face::Caption, note), row, theme.dim);
        let name_edges = (text_left, note_left - painter.scaled(GAP));
        let row = (name_edges, rect.top, rect.height);
        painter.write_row((Face::Mono, name), row, Fit::CutEnd, theme.text);
    }

    fn paint_error(
        &self,
        painter: &mut Painter,
        form: &BranchForm,
        corner: (f32, i32),
        is_fix_hovered: bool,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let top = self.name.top + (self.name.height + scale.size(ERROR_GAP)) as i32;
        if let Some(error) = &self.error
            && self.body.is_shown((top, error.height()))
        {
            let left = corner.0 + self.name.left;
            let icon_row = (left, corner.1 + top, scale.size(ERROR_LINE));
            painter.icon(Icon::Error, Size::S12, icon_row, theme.error);
            let text_left = left + scale.icon(Size::S12) + painter.scaled(ERROR_GAP);
            let error = error.clone().moved_to((text_left, corner.1 + top));
            painter.out.text(&error, theme.error);
        }
        if let Some(rect) = self.fix
            && self.body.is_shown((rect.top, rect.height))
        {
            let color = if is_fix_hovered {
                theme.text
            } else {
                theme.muted
            };
            let edges = (corner.0 + rect.left, corner.0 + rect.right());
            let row = (edges, corner.1 + rect.top, rect.height);
            painter.write_row((Face::Strong, form.fix), row, Fit::CutEnd, color);
            let bottom = row.1 + rect.height as i32 - 1;
            painter.out.fill(edges, bottom, scale.size(1.0), color);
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
            scroll_top: 0.0,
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
        let error = layout_with_error.error.as_ref().unwrap();
        assert_eq!(error.lines().len(), 2);
        let in_window = |rect| layout_with_error.body.in_window(rect);
        let parts = [
            layout_with_error.close,
            in_window(layout_with_error.base.unwrap()),
            in_window(layout_with_error.name),
            in_window(layout_with_error.fix.unwrap()),
            in_window(layout_with_error.check.unwrap()),
            layout_with_error.accept,
        ];
        for pair in parts.windows(2) {
            assert!(
                pair[0].top + pair[0].height as i32 <= pair[1].top,
                "{pair:?}"
            );
        }
        let (cancel, accept) = (layout_with_error.cancel, layout_with_error.accept);
        assert!(cancel.right() <= accept.left, "{cancel:?} {accept:?}");
        let middle = |rect: Rect| {
            let x = rect.left + rect.width / 2.0;

            (f64::from(x), f64::from(rect.top) + 5.0)
        };
        assert_eq!(
            layout_with_error.under(middle(in_window(layout_with_error.fix.unwrap()))),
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
