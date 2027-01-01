//! Окошко посреди окна: шапка, тело - пояснение с переносом, строки с флажками или файлы и
//! подпись - и ряд кнопок. Тело, которому мало высоты окна, прокручивается целиком. То, что под
//! указателем, определяется по той же раскладке, по которой окошко нарисовано.

use std::ops::Range;

use super::{
    CHECK, FilledButton, FilledButtonKind, GhostButton, Painter, RowBackground, RowState, Surface,
    button::{PlainButton, narrowed},
    window_body::{WINDOW_MARGIN, WindowBody},
};
use crate::{
    draw::{
        FILL_HOVER, Face, Fit, FloatingShape, Fonts, Icon, Item, Label, Paragraph, PixelRect, Rect,
        Row, Scale, Size, UiStyle,
        canvas::blend,
        work_counts::{CountedLayout, count_layout},
    },
    keys::KeyAction,
};

/// Подпись имени на фоне: поля и высота. Такое же поле отделяет её от пояснения.
const NAME_CHIP_PAD: f32 = 4.0;
const NAME_CHIP_HEIGHT: f32 = 18.0;
/// Промежуток после значка предупреждения и флажка. `ROW_OUTSET` - насколько подложка строки
/// выступает за её содержимое.
const ICON_GAP: f32 = 8.0;
const ROW_OUTSET: f32 = 8.0;

/// Раскладка окошка.
#[derive(Clone, Debug, PartialEq)]
pub struct ModalLayout {
    pub rect: Rect,
    /// На сколько шапка выше обычной: заголовок бывает в несколько строк.
    title_extra: usize,
    pub body: WindowBody,
    parts: BodyParts,
    buttons: Vec<Rect>,
}

/// Места частей тела от верха его содержимого.
#[derive(Clone, Debug, PartialEq)]
struct BodyParts {
    /// Ширина подписи имени; ноль, если её нет.
    name_width: f32,
    text_height: usize,
    list_top: i32,
    list_height: usize,
    note_top: i32,
    note_height: usize,
}

impl BodyParts {
    /// Раскладывает содержимое окошка `dialog` шириной `width` без полей. Возвращает и его высоту.
    fn new(painter: &Painter, dialog: &ModalDialog, width: f32) -> (Self, usize) {
        let scale = painter.style.scale;
        let name_width = name_width(painter, dialog).min(width);
        let text_height = match has_text(dialog) {
            true => text_label(painter, dialog, name_width, room((0.0, 0), width)).height(),
            false => 0,
        };
        let mut height = text_height;
        let list_top = height + scale.size(LIST_GAP);
        let list_height = match dialog.row_count() {
            0 => 0,
            count => count * scale.size(ROW) + 2 * scale.size(LIST_PAD),
        };
        if list_height > 0 {
            height = list_top + list_height;
        }
        let note_top = height + scale.size(NOTE_GAP);
        let note_height = match dialog.note {
            "" => 0,
            _ => note_label(painter, dialog, room((0.0, 0), width)).height(),
        };
        if note_height > 0 {
            height = note_top + note_height;
        }

        let parts = BodyParts {
            name_width,
            text_height,
            list_top: list_top as i32,
            list_height,
            note_top: note_top as i32,
            note_height,
        };

        (parts, height)
    }
}

impl ModalLayout {
    /// Раскладывает окошко `dialog` в области `area`: ширину подбирает по заголовку, пояснению и
    /// кнопкам до предела `dialog.width`, высоту - по содержимому до высоты области.
    pub fn new((style, fonts): (&UiStyle, &Fonts), dialog: &ModalDialog, area: PixelRect) -> Self {
        count_layout(CountedLayout::Dialog);
        let painter = &Painter {
            out: &mut super::DrawList::default(),
            style,
            fonts,
        };
        let scale = style.scale;
        let max_width = painter
            .scaled(dialog.width)
            .min(area.width as f32 - painter.scaled(2.0 * WINDOW_MARGIN))
            .max(0.0);
        let width = natural_width(painter, dialog).min(max_width);
        let content_width = (width - painter.scaled(2.0 * PAD_SIDE)).max(0.0);
        let (parts, body_height) = BodyParts::new(painter, dialog, content_width);
        let foot_height = scale.size(FOOT_GAP + BUTTON + PAD_BOTTOM);
        let head_height = scale.size(PAD_TOP + HEADER_HEIGHT) + scale.size(HEAD_GAP);
        let max_height = area.height.saturating_sub(2 * scale.size(WINDOW_MARGIN));
        // Заголовок не занимает места, без которого не видно ни строки тела.
        let min_body = body_height.min(scale.size(BODY_LINE));
        let max_title_extra = max_height.saturating_sub(head_height + min_body + foot_height);
        let title_height =
            title_label(painter, dialog, ((0.0, 0), width), max_title_extra).height();
        let title_extra = title_height.saturating_sub(scale.line(Face::Dialog));
        let head_height = head_height + title_extra;
        let max_body = max_height.saturating_sub(head_height + foot_height);
        let body = WindowBody::new(body_height, max_body.max(min_body), dialog.scroll_top);
        let foot_top = head_height + body.rect.height + scale.size(FOOT_GAP);
        let height = head_height + body.rect.height + foot_height;
        let centered = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: ((area.height as f32 - height as f32) / 3.0).max(0.0) as i32,
            width,
            height,
        };
        let (rect, _) = clamp_shifted(centered, dialog.shift, (area.width, area.height));
        let buttons_top = rect.top + foot_top as i32;

        ModalLayout {
            rect,
            title_extra,
            body: body.placed(rect, rect.top + head_height as i32),
            parts,
            buttons: button_rects(painter, dialog, rect, buttons_top),
        }
    }

    /// Сколько строк списка помещается в видимую часть тела.
    pub fn page_rows(&self, scale: Scale) -> usize {
        (self.body.rect.height / scale.size(ROW)).max(1)
    }

    /// Верх и низ строки `row` с флажком от верха содержимого тела.
    pub fn check_span(&self, scale: Scale, row: usize) -> (f32, f32) {
        let height = scale.size(ROW);
        let top = self.parts.list_top as usize + scale.size(LIST_PAD) + row * height;

        (top as f32, (top + height) as f32)
    }

    /// Верх и высота первой строки шапки.
    fn header_rows(&self, painter: &Painter) -> (i32, usize) {
        (
            self.rect.top + painter.style.scale.size(PAD_TOP) as i32,
            painter.style.scale.size(HEADER_HEIGHT),
        )
    }

    fn close_button(&self, painter: &Painter) -> Rect {
        let (top, height) = self.header_rows(painter);

        Rect {
            left: self.rect.right() - painter.scaled(PAD_SIDE - 4.0 + HEADER_HEIGHT),
            top,
            width: painter.scaled(HEADER_HEIGHT),
            height,
        }
    }

    /// Подложка списка файлов или строк с флажками от угла содержимого тела.
    fn list_rect(&self, painter: &Painter) -> Rect {
        Rect {
            left: painter.scaled(PAD_SIDE),
            top: self.parts.list_top,
            width: self.rect.width - painter.scaled(2.0 * PAD_SIDE),
            height: self.parts.list_height,
        }
    }

    /// Строка списка `row` между полями его подложки `list`.
    fn row_rect(&self, painter: &Painter, list: Rect, row: usize) -> Rect {
        let (padding, height) = (painter.scaled(LIST_PAD), painter.style.scale.size(ROW));

        Rect {
            left: list.left + padding,
            top: list.top + painter.style.scale.size(LIST_PAD) as i32 + (row * height) as i32,
            width: list.width - 2.0 * padding,
            height,
        }
    }

    /// Номера строк списка, которые видны хотя бы частично.
    fn shown_rows(&self, painter: &Painter, dialog: &ModalDialog) -> Range<usize> {
        let height = painter.style.scale.size(ROW);
        let first_top = self.parts.list_top as usize + painter.style.scale.size(LIST_PAD);
        let first = self.body.scroll_top().saturating_sub(first_top) / height;
        let bottom = self.body.scroll_top() + self.body.rect.height;
        let end = (bottom.saturating_sub(first_top).div_ceil(height)).min(dialog.row_count());

        first.min(end)..end
    }

    /// Что под точкой `at`. `painter` должен быть с теми же стилем и шрифтами, с какими окошко
    /// нарисовано.
    pub fn under(
        &self,
        painter: &Painter,
        dialog: &ModalDialog,
        at: (f64, f64),
    ) -> Option<ModalSpot> {
        if let Some(button) = self.buttons.iter().position(|rect| rect.contains(at)) {
            return Some(ModalSpot::Button(button));
        }
        if let Some(at) = self.body.point_inside(at) {
            if dialog.checks.is_empty() {
                return None;
            }
            let list = self.list_rect(painter);
            let mut rows = self.shown_rows(painter, dialog);
            let row = rows.find(|&row| {
                let rect = self.row_rect(painter, list, row);

                outset(rect, painter.scaled(ROW_OUTSET)).contains(at)
            });

            return row.map(ModalSpot::Check);
        }
        if dialog.close && self.close_button(painter).contains(at) {
            return Some(ModalSpot::Close);
        }
        let (top, height) = self.header_rows(painter);
        let header = Rect {
            height: (top - self.rect.top) as usize + height + self.title_extra,
            ..self.rect
        };

        header.contains(at).then_some(ModalSpot::Head)
    }

    /// Рисует окошко и затемнение вокруг него; `hovered` - что под указателем.
    pub fn paint(&self, painter: &mut Painter, dialog: &ModalDialog, hovered: Option<ModalSpot>) {
        painter.out.push(Item::Scrim(None));
        painter.float(self.rect, FloatingShape::Dialog);
        self.paint_head(painter, dialog, hovered == Some(ModalSpot::Close));
        self.body.paint(painter, |painter, corner| {
            self.paint_content(painter, dialog, corner, hovered);
        });
        for index in 0..self.buttons.len() {
            self.paint_button(
                painter,
                dialog,
                index,
                hovered == Some(ModalSpot::Button(index)),
            );
        }
    }

    fn paint_head(&self, painter: &mut Painter, dialog: &ModalDialog, hovered: bool) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (top, height) = self.header_rows(painter);
        if dialog.warning {
            let left = self.rect.left + painter.scaled(PAD_SIDE);
            painter.icon(Icon::Warning, Size::S16, (left, top, height), theme.warning);
        }
        let corner = (self.rect.left, scale.centered(Face::Dialog, top, height));
        let place = (corner, self.rect.width);
        let title = title_label(painter, dialog, place, self.title_extra);
        painter.out.text(&title, theme.text);
        if dialog.close {
            let ghost = GhostButton {
                rect: self.close_button(painter),
                radius: 4.0,
                surface: theme.raised,
                hovered,
                is_on: false,
                disabled: false,
            };
            painter.icon_button((Icon::X, theme.dim), ghost);
        }
    }

    /// Рисует содержимое тела, угол которого стоит в точке `corner`.
    fn paint_content(
        &self,
        painter: &mut Painter,
        dialog: &ModalDialog,
        corner: (f32, i32),
        hovered: Option<ModalSpot>,
    ) {
        let (theme, body, parts) = (painter.style.theme, &self.body, &self.parts);
        let content_width = self.rect.width - painter.scaled(2.0 * PAD_SIDE);
        let text_left = corner.0 + painter.scaled(PAD_SIDE);
        if body.is_shown((0, parts.text_height)) {
            let frame = room((text_left, corner.1), content_width);
            self.paint_name(painter, dialog, frame);
            let text = text_label(painter, dialog, parts.name_width, frame);
            painter.out.text(&text, theme.muted);
        }
        if body.is_shown((parts.list_top, parts.list_height)) {
            let list = self.list_rect(painter);
            let list = Rect {
                left: corner.0 + list.left,
                top: corner.1 + list.top,
                ..list
            };
            painter.bordered_rect(
                (list.left, list.right()),
                (list.top, list.height),
                (painter.scaled(10.0), 1.0),
                (theme.hair, theme.inset),
            );
            for row in self.shown_rows(painter, dialog) {
                let rect = self.row_rect(painter, list, row);
                if let Some(check) = dialog.checks.get(row) {
                    let is_selected = dialog.focus == Focus::Row(row);
                    let is_hovered = hovered == Some(ModalSpot::Check(row));
                    paint_check(painter, check, rect, (is_selected, is_hovered));
                } else if let Some(file) = dialog.files.get(row) {
                    paint_file(painter, file, rect);
                }
            }
        }
        if body.is_shown((parts.note_top, parts.note_height)) {
            let frame = room((text_left, corner.1 + parts.note_top), content_width);
            let note = note_label(painter, dialog, frame);
            painter.out.text(&note, theme.dim);
        }
    }

    /// Рисует подпись имени на фоне в начале пояснения, которое стоит в рамке `text`.
    fn paint_name(&self, painter: &mut Painter, dialog: &ModalDialog, text: Rect) {
        let width = self.parts.name_width;
        let line_height = painter.style.scale.size(BODY_LINE);
        if width == 0.0 || !self.body.is_shown((0, line_height)) {
            return;
        }
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let height = scale.size(NAME_CHIP_HEIGHT);
        let edges = (text.left, text.left + width);
        painter.out.round(
            edges,
            (text.top + (line_height as i32 - height as i32) / 2, height),
            painter.scaled(4.0),
            blend(theme.raised, theme.text, FILL_HOVER),
        );
        let padding = painter.scaled(NAME_CHIP_PAD);
        let row = (
            (edges.0 + padding, edges.1 - padding),
            text.top,
            line_height,
        );
        painter.write_row((Face::Mono, dialog.name), row, Fit::CutEnd, theme.text);
    }

    fn paint_button(
        &self,
        painter: &mut Painter,
        dialog: &ModalDialog,
        index: usize,
        hovered: bool,
    ) {
        let theme = &painter.style.theme;
        let (rect, (label, kind)) = (self.buttons[index], dialog.buttons[index]);
        let focus = dialog.focus == Focus::Button(index);
        let filled_kind = match kind {
            ButtonKind::Quiet | ButtonKind::Danger => {
                let color = match kind {
                    ButtonKind::Danger => theme.error,
                    _ => theme.text,
                };
                let button = PlainButton {
                    rect,
                    label,
                    padding: QUIET_PAD,
                    color,
                    surface: theme.raised,
                    hovered,
                    focus,
                };
                return painter.plain_button(button);
            }
            ButtonKind::Secondary => FilledButtonKind::Secondary,
            ButtonKind::Primary => FilledButtonKind::Primary,
        };
        painter.solid(FilledButton {
            rect,
            kind: filled_kind,
            surface: theme.raised,
            hovered,
            disabled: false,
            focus,
            icon: None,
            label,
            key: enter_key(kind).filter(|_| dialog.focus == Focus::Button(index)),
        });
    }
}

/// Рисует строку с флажком в месте `rect`: имя, директория и сведения справа.
fn paint_check(
    painter: &mut Painter,
    check: &Check,
    rect: Rect,
    (is_selected, is_hovered): (bool, bool),
) {
    let (theme, scale) = (&painter.style.theme, painter.style.scale);
    let row_colors = painter.row(RowBackground {
        rect: outset(rect, painter.scaled(ROW_OUTSET)),
        mark: match is_selected {
            true => RowState::Selected,
            false => RowState::Plain,
        },
        hovered: is_hovered,
        surface: Surface::Inset,
    });
    let check_side = scale.size(CHECK);
    let check_place = (
        rect.left,
        rect.top + (rect.height as i32 - check_side as i32) / 2,
    );
    painter.check_box(check_place, (check.is_checked, is_hovered), row_colors.fill);
    let left = rect.left + check_side as f32 + painter.scaled(ICON_GAP);
    let mut right = rect.right();
    if !check.aside.is_empty() {
        let place = ((left, right), rect.top, rect.height);
        right = painter.row_aside((Face::Small, check.aside), place, theme.dim)
            - painter.scaled(ICON_GAP);
    }
    let name_color = match check.is_muted {
        true => theme.muted,
        false => theme.text,
    };
    let row = ((left, right), rect.top, rect.height);
    painter.name_and_dir((check.name, check.dir), row, (name_color, row_colors.faint));
}

/// Рисует файл в месте `rect`: значок, имя, директория и число правок.
fn paint_file(painter: &mut Painter, file: &ModalFile, rect: Rect) {
    let theme = &painter.style.theme;
    let (icon, color) = match file.icon {
        Some(icon) => (icon, theme.dim),
        None => painter.file_icon(file.name, theme.dim),
    };
    let left = painter.row_icon(icon, (rect.left, rect.top, rect.height), color);
    let place = ((left, rect.right()), rect.top, rect.height);
    let aside_left = match file.aside {
        RowAside::Text(text) => painter.row_aside((Face::Small, text), place, theme.dim),
        RowAside::Count(count) => {
            painter.row_aside((Face::Small, &count.to_string()), place, theme.dim)
        }
        RowAside::Lines(added, deleted) => painter.line_totals((added, deleted), place),
    };
    let edges = (left, aside_left - painter.scaled(ICON_GAP));
    let row = (edges, rect.top, rect.height);
    painter.name_and_dir((file.name, file.dir), row, (theme.text, theme.dim));
}

/// Место `rect`, края которого раздвинуты на `distance`.
fn outset(rect: Rect, distance: f32) -> Rect {
    Rect {
        left: rect.left - distance,
        width: rect.width + 2.0 * distance,
        ..rect
    }
}

/// Рамка шириной `width` с углом `corner`, высота которой - по тексту.
fn room(corner: (f32, i32), width: f32) -> Rect {
    Rect {
        left: corner.0,
        top: corner.1,
        width,
        height: usize::MAX,
    }
}

/// Ширина окошка по содержимому: заголовку, пояснению, подписи и ряду кнопок. Строки списка места
/// не просят: окошко с ними стоит в полную ширину.
fn natural_width(painter: &Painter, dialog: &ModalDialog) -> f32 {
    if dialog.row_count() > 0 {
        return f32::INFINITY;
    }
    let endless = room((0.0, 0), f32::INFINITY);
    let name_width = name_width(painter, dialog);
    let (icon_room, close_room) = title_sides(painter, dialog);
    let title = (painter.fonts).label(
        Face::Dialog,
        dialog.title,
        endless,
        Fit::Wrap,
        painter.style.scale,
    );
    let mut width = icon_room + title.width() + close_room;
    if has_text(dialog) {
        let text = text_label(painter, dialog, name_width, endless);
        width = width.max(name_width).max(text.width());
    }
    if !dialog.note.is_empty() {
        width = width.max(note_label(painter, dialog, endless).width());
    }
    let buttons = button_widths(painter, dialog);
    let gaps = buttons.len().saturating_sub(1) as f32 * painter.scaled(BUTTON_GAP);
    let content_width = width.max(buttons.iter().sum::<f32>() + gaps).ceil();

    (content_width + painter.scaled(2.0 * PAD_SIDE)).max(painter.scaled(MIN_WIDTH))
}

/// Ширина подписи имени вместе с полями; ноль, если её нет.
fn name_width(painter: &Painter, dialog: &ModalDialog) -> f32 {
    match dialog.name {
        "" => 0.0,
        name => painter.width(Face::Mono, name) + painter.scaled(2.0 * NAME_CHIP_PAD),
    }
}

fn has_text(dialog: &ModalDialog) -> bool {
    !dialog.name.is_empty() || !dialog.text.is_empty()
}

/// Пояснение в рамке `frame`; первая строка начинается после подписи имени шириной `name_width`.
fn text_label(painter: &Painter, dialog: &ModalDialog, name_width: f32, frame: Rect) -> Label {
    let scale = painter.style.scale;
    let paragraph = Paragraph {
        runs: &[(Face::Body, dialog.text)],
        row_height: Some(scale.size(BODY_LINE)),
        indent: match name_width > 0.0 {
            true => name_width + painter.scaled(NAME_CHIP_PAD),
            false => 0.0,
        },
        base_face: None,
    };
    let text = painter.fonts.paragraph(paragraph, frame, Fit::Wrap, scale);

    text.moved_to((frame.left, frame.top))
}

/// Подпись под списком в рамке `frame`.
fn note_label(painter: &Painter, dialog: &ModalDialog, frame: Rect) -> Label {
    let scale = painter.style.scale;
    let runs = [(Face::Caption, dialog.note)];
    let paragraph = Paragraph::new(&runs).with_row_height(scale.size(NOTE));
    let note = painter.fonts.paragraph(paragraph, frame, Fit::Wrap, scale);

    note.moved_to((frame.left, frame.top))
}

/// Клавиша, под которую у кнопки вида `kind` есть место: Enter бывает только на основной.
fn enter_key(kind: ButtonKind) -> Option<KeyAction> {
    (kind == ButtonKind::Primary).then_some(KeyAction::ListAccept)
}

/// Место, занятое в шапке слева от заголовка значком предупреждения и справа крестиком.
fn title_sides(painter: &Painter, dialog: &ModalDialog) -> (f32, f32) {
    let icon_room = match dialog.warning {
        true => painter.style.scale.icon(Size::S16) + painter.scaled(ICON_GAP),
        false => 0.0,
    };
    let close_room = match dialog.close {
        true => painter.scaled(HEADER_HEIGHT - 4.0 + ICON_GAP),
        false => 0.0,
    };

    (icon_room, close_room)
}

/// Заголовок окошка шириной `width`, шапка которого начинается в точке `corner`: длинный
/// переносится между значком предупреждения и крестиком. Он выше одной строки не больше чем на
/// `max_extra`.
fn title_label(
    painter: &Painter,
    dialog: &ModalDialog,
    (corner, width): ((f32, i32), f32),
    max_extra: usize,
) -> Label {
    let scale = painter.style.scale;
    let (icon_room, close_room) = title_sides(painter, dialog);
    let frame = Rect {
        left: corner.0 + painter.scaled(PAD_SIDE) + icon_room,
        top: corner.1,
        width: width - painter.scaled(2.0 * PAD_SIDE) - icon_room - close_room,
        height: scale.line(Face::Dialog) + max_extra,
    };
    let title = (painter.fonts).label(Face::Dialog, dialog.title, frame, Fit::Wrap, scale);

    title.moved_to((frame.left, frame.top))
}

/// Ширина каждой кнопки по её подписи.
fn button_widths(painter: &Painter, dialog: &ModalDialog) -> Vec<f32> {
    // Место под клавишу есть и у невыбранной кнопки: иначе она и её соседи сдвигались бы с выбором.
    let width = |&(label, kind): &(&str, ButtonKind)| match kind.is_left() {
        true => painter.width(Face::Strong, label) + painter.scaled(2.0 * QUIET_PAD),
        false => painter.solid_width(BUTTON, (None, label, enter_key(kind))),
    };

    dialog.buttons.iter().map(width).collect()
}

/// Места кнопок окошка `rect` в ряду с верхом `top`. Тихие и опасная стоят от левого края,
/// остальные прижаты к правому. В узком окошке сужаются самые широкие.
fn button_rects(painter: &Painter, dialog: &ModalDialog, rect: Rect, top: i32) -> Vec<Rect> {
    let gap = painter.scaled(BUTTON_GAP);
    let count = dialog.buttons.len();
    let row_width = rect.width - painter.scaled(2.0 * PAD_SIDE);
    let widths = narrowed(
        button_widths(painter, dialog),
        row_width - count.saturating_sub(1) as f32 * gap,
    );
    let mut rects: Vec<Rect> = (dialog.buttons.iter().zip(widths))
        .map(|(&(_, kind), width)| {
            let height = match kind.is_left() {
                true => BUTTON_SMALL,
                false => BUTTON,
            };

            Rect {
                left: 0.0,
                top: top + painter.scaled((BUTTON - height) / 2.0) as i32,
                width,
                height: painter.style.scale.size(height),
            }
        })
        .collect();
    let is_left = |index: usize| dialog.buttons[index].1.is_left();
    let mut next_left = rect.left + painter.scaled(PAD_SIDE);
    for index in (0..count).filter(|&index| is_left(index)) {
        rects[index].left = next_left;
        next_left += rects[index].width + gap;
    }
    let mut next_right = rect.right() - painter.scaled(PAD_SIDE);
    for index in (0..count).rev().filter(|&index| !is_left(index)) {
        rects[index].left = next_right - rects[index].width;
        next_right -= rects[index].width + gap;
    }

    rects
}

/// Размеры окошка при масштабе 1: поля 20/24/16, шапка 24, промежутки 8, 12 и 20, строка пояснения
/// 20, строки списка 24 с полями 12, кнопки 32 (тихие 28) с полями 16 (12) через 8.
pub(crate) const PAD_TOP: f32 = 20.0;
pub(crate) const PAD_SIDE: f32 = 24.0;
pub(crate) const PAD_BOTTOM: f32 = 16.0;
pub(crate) const HEADER_HEIGHT: f32 = 24.0;
pub(crate) const HEAD_GAP: f32 = 8.0;
pub(crate) const BODY_LINE: f32 = 20.0;
pub(crate) const LIST_GAP: f32 = 12.0;
pub(crate) const LIST_PAD: f32 = 12.0;
pub(crate) const ROW: f32 = 24.0;
pub(crate) const NOTE_GAP: f32 = 8.0;
pub(crate) const NOTE: f32 = 16.0;
pub(crate) const FOOT_GAP: f32 = 20.0;
pub(crate) const BUTTON: f32 = 32.0;
pub(crate) const BUTTON_SMALL: f32 = 28.0;
pub(crate) const BUTTON_GAP: f32 = 8.0;
pub(crate) const QUIET_PAD: f32 = 12.0;

/// Наименьшая ширина окошка.
const MIN_WIDTH: f32 = 320.0;

/// Вид кнопки окошка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ButtonKind {
    /// Без подложки, слева (`pc-btn-quiet`).
    Quiet,
    /// Без подложки, красная надпись, слева (`pc-btn-danger-quiet`).
    Danger,
    /// С рамкой, справа (`pc-btn-secondary`).
    Secondary,
    /// Залитая, справа (`pc-btn-primary`). Когда выбрана, на ней показана клавиша Enter.
    Primary,
}

impl Painter<'_> {
    /// Рисует у правого края полосы, сколько строк добавлено и удалено; возвращает левый край.
    pub fn line_totals(
        &mut self,
        (added, deleted): (usize, usize),
        ((start, right), top, height): Row,
    ) -> f32 {
        let theme = &self.style.theme;
        let mut left = right;
        for (sign, count, color) in [('-', deleted, theme.deleted), ('+', added, theme.added)] {
            if count > 0 {
                let gap = if left < right { self.scaled(6.0) } else { 0.0 };
                let text = format!("{sign}{count}");
                let row = ((start, left - gap), top, height);
                left = self.row_aside((Face::Small, &text), row, color);
            }
        }

        left
    }
}

impl ButtonKind {
    pub(crate) fn is_left(self) -> bool {
        matches!(self, ButtonKind::Quiet | ButtonKind::Danger)
    }
}

/// Что выбрано клавишами: строка списка или кнопка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Focus {
    Row(usize),
    Button(usize),
}

/// Что в окошке под указателем.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModalSpot {
    Button(usize),
    /// Строка списка с флажком.
    Check(usize),
    /// Кнопка закрытия в шапке.
    Close,
    /// Шапка: за неё окошко можно тянуть.
    Head,
}

/// Строка списка: имя файла, приглушённый каталог и флажок.
pub struct Check<'a> {
    pub name: &'a str,
    pub dir: &'a str,
    pub is_checked: bool,
    /// Сведения у правого края; пусто - их нет.
    pub aside: &'a str,
    /// Имя приглушено: файла на диске нет.
    pub is_muted: bool,
}

/// Сведения у правого края строки списка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAside<'a> {
    Text(&'a str),
    /// Число правок в файле.
    Count(usize),
    /// Сколько строк добавлено и удалено.
    Lines(usize, usize),
}

/// Строка списка окошка, которую только показывают: файл и директория от корня проекта либо коммит и
/// его автор.
#[derive(Clone, Copy, Debug)]
pub struct ModalFile<'a> {
    /// `None` - строка о файле, и значок выбирается по его имени.
    pub icon: Option<Icon>,
    pub name: &'a str,
    pub dir: &'a str,
    pub aside: RowAside<'a>,
}

/// Что показывает окошко.
pub struct ModalDialog<'a> {
    /// Предел ширины при масштабе 1; окошко уже него, когда содержимому хватает меньшего.
    pub width: f32,
    /// Значок предупреждения перед заголовком.
    pub warning: bool,
    pub title: &'a str,
    /// Есть кнопка закрытия.
    pub close: bool,
    /// Имя файла в начале пояснения, подписью на фоне кода. Если пустое, подписи нет.
    pub name: &'a str,
    pub text: &'a str,
    /// Список: строки с флажками или файлы, но не те и другие вместе.
    pub checks: &'a [Check<'a>],
    pub files: &'a [ModalFile<'a>],
    /// На сколько пикселей прокручено тело.
    pub scroll_top: f32,
    /// Приглушённая подпись под списком. Если пустая, её нет.
    pub note: &'a str,
    pub buttons: &'a [(&'a str, ButtonKind)],
    pub focus: Focus,
    /// На сколько пикселей окошко сдвинуто от места посреди окна.
    pub shift: (f32, f32),
}

impl ModalDialog<'_> {
    fn row_count(&self) -> usize {
        self.checks.len().max(self.files.len())
    }
}

/// Сдвигает окошко `rect` на `shift`, не давая ему выйти за область `width` на `height`. Возвращает
/// место и оставшийся сдвиг: доли пикселя в нём сохраняются, иначе медленное перетаскивание,
/// сложенное из мелких шагов, отставало бы от указателя.
pub fn clamp_shifted(
    rect: Rect,
    shift: (f32, f32),
    (width, height): (usize, usize),
) -> (Rect, (f32, f32)) {
    let left = (rect.left + shift.0).clamp(0.0, (width as f32 - rect.width).max(0.0));
    let max_top = (height as i32 - rect.height as i32).max(0);
    let top_shift = shift.1.clamp(-rect.top as f32, (max_top - rect.top) as f32);
    let top = rect.top + top_shift.round() as i32;
    let shift = (left - rect.left, top_shift);

    (Rect { left, top, ..rect }, shift)
}

#[cfg(test)]
mod tests {
    use super::super::tests::window_area;
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, label_check::check_labels};
    use crate::keys::{KeyName, Mods, Shortcut, ShortcutLabels};

    const TEXT: &str = "изменён на диске; во вкладке несохранённые правки, и их можно записать \
        поверх или взять текст с диска вместо них.";

    #[test]
    fn shifted_window_stays_within_its_area() {
        let rect = Rect {
            left: 40.0,
            top: 30,
            width: 100.0,
            height: 50,
        };
        let shifted = |shift, size| {
            let (place, rest) = clamp_shifted(rect, shift, size);

            ((place.left, place.top), rest)
        };
        let size = (200, 120);
        assert_eq!(shifted((5.0, 0.4), size), ((45.0, 30), (5.0, 0.4)));
        assert_eq!(shifted((-500.0, -500.0), size), ((0.0, 0), (-40.0, -30.0)));
        assert_eq!(shifted((500.0, 500.0), size), ((100.0, 70), (60.0, 40.0)));
        // Окошко больше области прижато к её началу.
        assert_eq!(shifted((7.0, 7.0), (80, 40)), ((0.0, 0), (-40.0, -30.0)));
    }

    fn warning_dialog<'a>(buttons: &'a [(&'a str, ButtonKind)]) -> ModalDialog<'a> {
        ModalDialog {
            width: 380.0,
            warning: true,
            title: "Файл изменён",
            close: true,
            name: "a.php",
            text: TEXT,
            checks: &[],
            files: &[],
            scroll_top: 0.0,
            note: "",
            buttons,
            focus: Focus::Button(1),
            shift: (0.0, 0.0),
        }
    }

    /// Длинный заголовок продолжается на следующих строках, а пояснение и кнопки стоят ниже него.
    #[test]
    fn long_title_goes_to_the_next_line() {
        let fonts = Fonts::new();
        let long_title = "Для подсветки ERB нужен файл грамматики embedded_template.so";
        let drawn = |title: &str, width: usize| {
            let mut out = DrawList::default();
            let buttons = [("Да", ButtonKind::Primary)];
            let dialog = ModalDialog {
                title,
                ..warning_dialog(&buttons)
            };
            let area = PixelRect {
                width,
                height: 700,
                ..window_area()
            };
            let layout = ModalLayout::new((&DEFAULT_STYLE, &fonts), &dialog, area);
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            layout.paint(painter, &dialog, None);
            assert!(check_labels([&out], (width, 700)).is_empty(), "{out:?}");
            let texts = out.texts().into_iter();
            let title_rows = texts.take_while(|it| it.text != dialog.name).inspect(|it| {
                let left = layout.rect.left;
                assert!(it.left >= left && it.left + it.width <= layout.rect.right());
            });

            (title_rows.count(), layout.rect.height)
        };
        let (row_count, height) = drawn("Файл изменён", 1000);
        assert_eq!(row_count, 1);
        let line_height = DEFAULT_STYLE.scale.line(Face::Dialog);
        assert_eq!(drawn(long_title, 1000), (2, height + line_height));
        assert!(drawn(long_title, 260).0 > 2);
    }

    /// Ширина окошка - по содержимому: от наименьшей до предела, а в узком окне - по окну.
    #[test]
    fn width_follows_the_text_up_to_the_limit() {
        let fonts = Fonts::new();
        let width = |title: &str, text: &str, area_width: usize| {
            let buttons = [("Да", ButtonKind::Primary)];
            let dialog = ModalDialog {
                title,
                name: "",
                text,
                width: 560.0,
                ..warning_dialog(&buttons)
            };
            let area = PixelRect {
                width: area_width,
                height: 700,
                ..window_area()
            };

            ModalLayout::new((&DEFAULT_STYLE, &fonts), &dialog, area)
                .rect
                .width
        };
        assert_eq!(width("Файл", "изменён", 1000), MIN_WIDTH);
        let middle = "Файл изменён на диске, пока его правили в редакторе";
        let middle_width = width("Файл", middle, 1000);
        assert!(MIN_WIDTH < middle_width && middle_width < 560.0);
        assert!(width(middle, "", 1000) > middle_width, "заголовок крупнее");
        assert_eq!(width("Файл", TEXT, 1000), 560.0);
        assert_eq!(width("Файл", TEXT, 400), 400.0 - 2.0 * WINDOW_MARGIN);
    }

    /// Выбор кнопки клавишами не двигает ни кнопок, ни краёв окошка.
    #[test]
    fn buttons_stay_in_place_when_the_choice_moves() {
        let fonts = Fonts::new();
        let enter = Shortcut {
            mods: Mods::NONE,
            key: KeyName::Enter,
        };
        let style = UiStyle {
            keys: ShortcutLabels::new([(KeyAction::ListAccept, enter)]),
            ..DEFAULT_STYLE
        };
        let buttons = [
            ("Не заменять", ButtonKind::Secondary),
            ("Заменить всё", ButtonKind::Primary),
        ];
        let places = [Focus::Button(0), Focus::Button(1)].map(|focus| {
            let dialog = ModalDialog {
                text: "",
                focus,
                ..warning_dialog(&buttons)
            };
            let layout = ModalLayout::new((&style, &fonts), &dialog, window_area());

            (layout.rect, layout.buttons)
        });
        assert_eq!(places[0], places[1]);
    }

    /// Окошко выше окна прокручивает всё тело, а шапка и кнопки остаются на месте.
    #[test]
    fn body_of_a_tall_dialog_scrolls_between_the_head_and_the_buttons() {
        let fonts = Fonts::new();
        let names: Vec<String> = (0..40).map(|row| format!("f{row:02}.rs")).collect();
        let files: Vec<ModalFile> = (names.iter())
            .map(|name| ModalFile {
                icon: None,
                name,
                dir: "src/",
                aside: RowAside::Count(1),
            })
            .collect();
        let buttons = [("Нет", ButtonKind::Quiet), ("Да", ButtonKind::Primary)];
        let area = PixelRect {
            width: 600,
            height: 400,
            ..window_area()
        };
        let drawn = |scroll_top: f32| {
            let dialog = ModalDialog {
                files: &files,
                scroll_top,
                ..warning_dialog(&buttons)
            };
            let layout = ModalLayout::new((&DEFAULT_STYLE, &fonts), &dialog, area);
            let mut out = DrawList::default();
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            layout.paint(painter, &dialog, None);
            assert_eq!(check_labels([&out], (600, 400)), []);
            let texts: Vec<String> = out.texts().iter().map(|it| it.text.to_owned()).collect();

            (layout, texts)
        };
        let has = |texts: &[String], text: &str| texts.iter().any(|it| it == text);
        let (layout, texts) = drawn(0.0);
        assert_eq!(
            layout.rect.height,
            400 - 2 * DEFAULT_STYLE.scale.size(WINDOW_MARGIN)
        );
        assert!(has(&texts, "a.php") && has(&texts, "f00.rs") && !has(&texts, "f39.rs"));
        let end = layout.body.max_scroll();
        let (scrolled, texts) = drawn(end + 1000.0);
        assert_eq!(
            (scrolled.rect, &scrolled.buttons),
            (layout.rect, &layout.buttons)
        );
        assert!(
            !has(&texts, "a.php"),
            "пояснение прокручено вместе со списком"
        );
        assert!(has(&texts, "f39.rs") && !has(&texts, "f00.rs"));
        for texts in [texts, drawn(end / 2.0).1] {
            for shown in ["Файл изменён", "Да", "Нет"] {
                assert!(has(&texts, shown), "{shown}: {texts:?}");
            }
        }
    }

    #[test]
    fn point_hits_what_is_drawn_there() {
        let (fonts, mut out) = (Fonts::new(), DrawList::default());
        let painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let checks = [true, false].map(|is_checked| Check {
            name: "a.php",
            dir: "",
            is_checked,
            aside: "",
            is_muted: false,
        });
        let buttons = [("Нет", ButtonKind::Danger), ("Да", ButtonKind::Primary)];
        let dialog = ModalDialog {
            checks: &checks,
            files: &[],
            scroll_top: 0.0,
            ..warning_dialog(&buttons)
        };
        let rect = PixelRect {
            width: 1000,
            height: 700,
            ..window_area()
        };
        let layout = ModalLayout::new((&DEFAULT_STYLE, &fonts), &dialog, rect);
        let Rect { left, top, .. } = layout.rect;
        let spot_at =
            |x: f32, y: i32| layout.under(&painter, &dialog, (f64::from(x), f64::from(y)));
        assert_eq!(spot_at(left + 60.0, top + 5), Some(ModalSpot::Head));
        assert_eq!(spot_at(left + 60.0, top + 44), None, "пояснение");
        assert_eq!(spot_at(left + 350.0, top + 30), Some(ModalSpot::Close));
        let first_row = layout.body.rect.top + layout.parts.list_top + LIST_PAD as i32;
        assert_eq!(spot_at(left + 60.0, first_row), Some(ModalSpot::Check(0)));
        assert_eq!(
            spot_at(left + 60.0, first_row + 47),
            Some(ModalSpot::Check(1))
        );
        assert_eq!(spot_at(left + 60.0, first_row + 48), None);
        for (index, button) in layout.buttons.iter().enumerate() {
            let hit = spot_at(button.left + 1.0, button.top + 1);
            assert_eq!(hit, Some(ModalSpot::Button(index)));
        }
        assert_eq!(spot_at(left - 1.0, top + 5), None);
        // Без кнопки закрытия на её месте - шапка.
        let without_close = ModalDialog {
            close: false,
            ..warning_dialog(&buttons)
        };
        let close_place = (f64::from(left + 350.0), f64::from(top + 30));
        assert_eq!(
            layout.under(&painter, &without_close, close_place),
            Some(ModalSpot::Head)
        );
    }
}
