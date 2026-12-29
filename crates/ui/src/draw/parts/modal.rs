//! Окошко посреди окна: шапка, пояснение с переносом, строки с флажками или файлы и ряд кнопок. То, что под
//! указателем, определяется по той же раскладке, по которой окошко нарисовано.

use std::ops::Range;

use super::{
    CHECK, FilledButton, FilledButtonKind, GhostButton, Painter, RowBackground, RowState, Surface,
};
use crate::{
    draw::{
        FILL_HOVER, Face, Fit, FloatingShape, Fonts, Icon, Item, Label, PixelRect, Rect, Size,
        UiStyle,
        canvas::blend,
        work_counts::{CountedLayout, count_layout},
    },
    keys::KeyAction,
};

/// Подпись имени на фоне: поля и высота. Такое же поле отделяет её от пояснения.
const NAME_CHIP_PAD: f32 = 4.0;
const NAME_CHIP_HEIGHT: f32 = 18.0;
/// Промежутки: после значка предупреждения и флажка, перед директорией. `ROW_OUTSET` - насколько
/// подложка строки выступает за её содержимое.
const ICON_GAP: f32 = 8.0;
const DIR_GAP: f32 = 6.0;
const ROW_OUTSET: f32 = 8.0;

/// Раскладка окошка.
#[derive(Clone, Debug, PartialEq)]
pub struct ModalLayout {
    pub rect: Rect,
    /// Сколько строк списка видно сразу: в низком окне меньше `VISIBLE_ROWS`.
    pub page: usize,
    /// На сколько шапка выше обычной: заголовок бывает в несколько строк.
    title_extra: usize,
    /// Строки пояснения; первая стоит после подписи имени.
    lines: Vec<String>,
    /// Ширина подписи имени; ноль, если её нет.
    name_width: f32,
    list_top: i32,
    note_top: i32,
    buttons: Vec<Rect>,
}

impl ModalLayout {
    /// Раскладывает окошко `dialog` в области `area`.
    pub fn new((style, fonts): (&UiStyle, &Fonts), dialog: &ModalDialog, area: PixelRect) -> Self {
        count_layout(CountedLayout::Dialog);
        let (scale, ui) = (style.scale, style.scale.ui);
        let width = (dialog.width * ui)
            .min(area.width as f32 - 16.0 * ui)
            .max(0.0);
        let max_width = width - 2.0 * PAD_SIDE * ui;
        let name_width = match dialog.name {
            "" => 0.0,
            name => fonts.width(Face::Mono, name, scale) + 2.0 * NAME_CHIP_PAD * ui,
        };
        let first_line_indent = if name_width > 0.0 {
            name_width + NAME_CHIP_PAD * ui
        } else {
            0.0
        };
        let mut lines = wrap(
            (style, fonts, Face::Body),
            dialog.text,
            max_width,
            first_line_indent,
        );
        if name_width == 0.0 && dialog.text.is_empty() {
            lines.clear();
        }
        let title = title_label((style, fonts), dialog, (0.0, 0), width);
        let title_extra = (title.height()).saturating_sub(scale.line(Face::Dialog));
        let mut height = (PAD_TOP + HEADER_HEIGHT + HEAD_GAP) * ui
            + title_extra as f32
            + lines.len() as f32 * BODY_LINE * ui;
        let list_offset = height;
        // Место подписи под строками с флажками оставлено всегда: она появляется вместе с выбранной
        // строкой.
        let has_note = !dialog.note.is_empty() || !dialog.checks.is_empty();
        let note_height = if has_note { NOTE_GAP + NOTE } else { 0.0 };
        let fixed_height = height
            + (LIST_GAP + 2.0 * LIST_PAD + note_height + FOOT_GAP + BUTTON + PAD_BOTTOM) * ui;
        let rows_height = (area.height as f32 - fixed_height).max(0.0);
        let page = ((rows_height / (ROW * ui)) as usize).clamp(1, VISIBLE_ROWS);
        let row_count = dialog.visible_rows(page).len();
        if row_count > 0 {
            height += (LIST_GAP + 2.0 * LIST_PAD) * ui + row_count as f32 * ROW * ui;
        }
        let note_offset = height + NOTE_GAP * ui;
        if !dialog.note.is_empty() {
            height += (NOTE_GAP + NOTE) * ui;
        }
        height += (FOOT_GAP + BUTTON + PAD_BOTTOM) * ui;
        let centered = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: ((area.height as f32 - height) / 3.0).max(0.0) as i32,
            width,
            height: height as usize,
        };
        let (rect, _) = clamp_shifted(centered, dialog.shift, (area.width, area.height));
        let buttons_top = rect.top + (height - (PAD_BOTTOM + BUTTON) * ui) as i32;

        ModalLayout {
            rect,
            page,
            title_extra,
            lines,
            name_width,
            list_top: rect.top + (list_offset + LIST_GAP * ui) as i32,
            note_top: rect.top + note_offset as i32,
            buttons: button_rects((style, fonts), dialog, rect, buttons_top),
        }
    }

    /// Верх и высота первой строки шапки.
    fn header_rows(&self, painter: &Painter) -> (i32, usize) {
        (
            self.rect.top + painter.scaled(PAD_TOP) as i32,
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

    /// Подложка списка файлов или строк с флажками: над ней колесо листает его.
    pub fn list_rect(&self, painter: &Painter, dialog: &ModalDialog) -> Option<Rect> {
        let row_count = dialog.visible_rows(self.page).len();
        let scale = painter.style.scale;

        (row_count > 0).then(|| Rect {
            left: self.rect.left + painter.scaled(PAD_SIDE),
            top: self.list_top,
            width: self.rect.width - painter.scaled(2.0 * PAD_SIDE),
            height: row_count * scale.size(ROW) + 2 * painter.scaled(LIST_PAD) as usize,
        })
    }

    /// Подложка строки с флажком, `row`-й среди видимых.
    fn check_row(&self, painter: &Painter, row: usize) -> Rect {
        let (padding, height) = (painter.scaled(LIST_PAD), painter.style.scale.size(ROW));
        let width = self.rect.width - painter.scaled(2.0 * PAD_SIDE);

        Rect {
            left: self.rect.left + painter.scaled(PAD_SIDE) + padding - painter.scaled(ROW_OUTSET),
            top: self.list_top + padding as i32 + (row * height) as i32,
            width: width - 2.0 * padding + painter.scaled(2.0 * ROW_OUTSET),
            height,
        }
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
        let mut checks = dialog.visible_checks(self.page).enumerate();
        let check = checks.find(|&(row, _)| self.check_row(painter, row).contains(at));
        if let Some((_, (index, _))) = check {
            return Some(ModalSpot::Check(index));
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
        self.paint_text(painter, dialog);
        if let Some(rect) = self.list_rect(painter, dialog) {
            self.paint_list(painter, dialog, rect);
            self.paint_checks(painter, dialog, rect, hovered);
            self.paint_files(painter, dialog, rect);
        }
        if !dialog.note.is_empty() {
            let (scale, theme) = (painter.style.scale, &painter.style.theme);
            let top = scale.centered(Face::Caption, self.note_top, scale.size(NOTE));
            let at = (self.rect.left + painter.scaled(PAD_SIDE), top);
            painter.write(Face::Caption, dialog.note, at, theme.dim);
        }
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
        let look = (painter.style, painter.fonts);
        let title = title_label(look, dialog, corner, self.rect.width);
        painter.out.label(&title, theme.text);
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

    fn paint_text(&self, painter: &mut Painter, dialog: &ModalDialog) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (top, height) = self.header_rows(painter);
        let left = self.rect.left + painter.scaled(PAD_SIDE);
        let line_height = scale.size(BODY_LINE);
        let text_top =
            top + self.title_extra as i32 + (height as f32 + painter.scaled(HEAD_GAP)) as i32;
        let mut first_left = left;
        if self.name_width > 0.0 {
            let name_height = scale.size(NAME_CHIP_HEIGHT);
            let top = text_top + (line_height as i32 - name_height as i32) / 2;
            let fill = blend(theme.raised, theme.text, FILL_HOVER);
            painter.out.round(
                (left, left + self.name_width),
                (top, name_height),
                painter.scaled(4.0),
                fill,
            );
            let at = (
                left + painter.scaled(NAME_CHIP_PAD),
                scale.centered(Face::Mono, text_top, line_height),
            );
            painter.write(Face::Mono, dialog.name, at, theme.text);
            first_left = left + self.name_width + painter.scaled(NAME_CHIP_PAD);
        }
        for (index, text) in self.lines.iter().enumerate() {
            let line_top = scale.centered(
                Face::Body,
                text_top + (index * line_height) as i32,
                line_height,
            );
            let line_left = if index == 0 { first_left } else { left };
            painter.write(
                Face::Body,
                text.trim_end(),
                (line_left, line_top),
                theme.muted,
            );
        }
    }

    /// Рисует подложку списка, а если видны не все строки - и ползунок справа.
    fn paint_list(&self, painter: &mut Painter, dialog: &ModalDialog, rect: Rect) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let padding = painter.scaled(LIST_PAD);
        painter.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (painter.scaled(10.0), 1.0),
            (theme.hair, theme.inset),
        );
        let (rows, row_count) = (dialog.visible_rows(self.page), dialog.row_count());
        if rows.len() < row_count {
            let track_height = (rows.len() * scale.size(ROW)) as f32;
            let share = |count: usize| count as f32 / row_count as f32 * track_height;
            let width = painter.scaled(4.0);
            let thumb_left = rect.right() - padding / 2.0 - width / 2.0;
            let thumb_top = rect.top as f32 + padding + share(rows.start);
            painter.out.round(
                (thumb_left, thumb_left + width),
                (thumb_top as i32, share(rows.len()) as usize),
                width / 2.0,
                theme.strong,
            );
        }
    }

    /// Рисует видимые строки с флажками.
    fn paint_checks(
        &self,
        painter: &mut Painter,
        dialog: &ModalDialog,
        list_rect: Rect,
        hovered_spot: Option<ModalSpot>,
    ) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let padding = painter.scaled(LIST_PAD);
        for (row, (index, check)) in dialog.visible_checks(self.page).enumerate() {
            let rect = self.check_row(painter, row);
            let is_selected = dialog.focus == Focus::Row(index);
            let is_hovered = hovered_spot == Some(ModalSpot::Check(index));
            let row_colors = painter.row(RowBackground {
                rect,
                mark: if is_selected {
                    RowState::Selected
                } else {
                    RowState::Plain
                },
                hovered: is_hovered,
                surface: Surface::Inset,
            });
            let check_side = scale.size(CHECK);
            let check_place = (
                list_rect.left + padding,
                rect.top + (rect.height as i32 - check_side as i32) / 2,
            );
            painter.check_box(check_place, (check.is_checked, is_hovered), row_colors.fill);
            let text_left = check_place.0 + check_side as f32 + painter.scaled(ICON_GAP);
            let at = (text_left, scale.centered(Face::Body, rect.top, rect.height));
            let name_color = if check.is_muted {
                theme.muted
            } else {
                theme.text
            };
            let text_left = text_left
                + painter.write(Face::Body, check.name, at, name_color)
                + painter.scaled(DIR_GAP);
            let mut text_right = list_rect.right() - padding;
            if !check.aside.is_empty() {
                let place = (text_right, rect.top, rect.height);
                text_right = painter.row_aside((Face::Small, check.aside), place, theme.dim)
                    - painter.scaled(ICON_GAP);
            }
            let has_dir_room = text_left + painter.width(Face::Caption, check.dir) <= text_right;
            if !check.dir.is_empty() && has_dir_room {
                let at = (
                    text_left,
                    scale.centered(Face::Caption, rect.top, rect.height),
                );
                painter.write(Face::Caption, check.dir, at, row_colors.faint);
            }
        }
    }

    /// Рисует видимые файлы: значок, имя, директория и число правок.
    fn paint_files(&self, painter: &mut Painter, dialog: &ModalDialog, rect: Rect) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (padding, row_height) = (painter.scaled(LIST_PAD), scale.size(ROW));
        let (left, right) = (rect.left + padding, rect.right() - padding);
        for (index, file) in dialog.visible_files(self.page).iter().enumerate() {
            let top = rect.top + padding as i32 + (index * row_height) as i32;
            let (icon, color) = match file.icon {
                Some(icon) => (icon, theme.dim),
                None => painter.file_icon(file.name, theme.dim),
            };
            let text_left = painter.row_icon(icon, (left, top, row_height), color);
            let place = (right, top, row_height);
            let count_left = match file.aside {
                RowAside::Text(text) => painter.row_aside((Face::Small, text), place, theme.dim),
                RowAside::Count(count) => {
                    painter.row_aside((Face::Small, &count.to_string()), place, theme.dim)
                }
                RowAside::Lines(added, deleted) => painter.line_totals((added, deleted), place),
            };
            let max_right = count_left - painter.scaled(ICON_GAP);
            let max_width = (max_right - text_left).max(0.0);
            let name = painter.fonts.fit(Face::Body, file.name, max_width, scale);
            let name_top = scale.centered(Face::Body, top, row_height);
            painter.out.text(&name, (text_left, name_top), theme.text);
            let dir_left = text_left + name.width() + painter.scaled(DIR_GAP);
            let max_width = (max_right - dir_left).max(0.0);
            let dir = painter
                .fonts
                .fit_start(Face::Caption, file.dir, max_width, scale);
            let dir_top = scale.centered(Face::Caption, top, row_height);
            painter.out.text(&dir, (dir_left, dir_top), theme.dim);
        }
    }

    fn paint_button(
        &self,
        painter: &mut Painter,
        dialog: &ModalDialog,
        index: usize,
        hovered: bool,
    ) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (rect, (label, kind)) = (self.buttons[index], dialog.buttons[index]);
        let focus = dialog.focus == Focus::Button(index);
        let filled_kind = match kind {
            ButtonKind::Quiet | ButtonKind::Danger => {
                if focus {
                    painter.focus_ring(rect, painter.scaled(6.0), theme.raised);
                }
                let ghost = GhostButton {
                    rect,
                    radius: 6.0,
                    surface: theme.raised,
                    hovered,
                    is_on: false,
                    disabled: false,
                };
                painter.ghost(ghost, theme.text);
                let color = if kind == ButtonKind::Danger {
                    theme.error
                } else {
                    theme.text
                };
                let top = scale.centered(Face::Strong, rect.top, rect.height);
                let at = (rect.left + painter.scaled(QUIET_PAD), top);
                painter.write(Face::Strong, label, at, color);
                return;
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
            key: enter_key(dialog, index),
        });
    }
}

/// Клавиша на кнопке `index`: Enter показывается на основной, когда она выбрана.
fn enter_key(dialog: &ModalDialog, index: usize) -> Option<KeyAction> {
    let is_primary = dialog.buttons[index].1 == ButtonKind::Primary;

    (is_primary && dialog.focus == Focus::Button(index)).then_some(KeyAction::ListAccept)
}

/// Заголовок окошка шириной `width`, шапка которого начинается в точке `corner`: длинный переносится
/// между значком предупреждения и крестиком.
fn title_label(
    (style, fonts): (&UiStyle, &Fonts),
    dialog: &ModalDialog,
    corner: (f32, i32),
    width: f32,
) -> Label {
    let (scale, ui) = (style.scale, style.scale.ui);
    let icon_room = match dialog.warning {
        true => scale.icon(Size::S16) + ICON_GAP * ui,
        false => 0.0,
    };
    let close_room = match dialog.close {
        true => (HEADER_HEIGHT - 4.0 + ICON_GAP) * ui,
        false => 0.0,
    };
    let frame = Rect {
        left: corner.0 + PAD_SIDE * ui + icon_room,
        top: corner.1,
        width: width - 2.0 * PAD_SIDE * ui - icon_room - close_room,
        height: usize::MAX,
    };
    let title = fonts.label(Face::Dialog, dialog.title, frame, Fit::Wrap, scale);

    title.moved_to((frame.left, frame.top))
}

/// Переносит текст `text` начертания `face` на строки не шире `max_width`. В первой строке уже занято
/// `line_width`.
pub(super) fn wrap(
    (style, fonts, face): (&UiStyle, &Fonts, Face),
    text: &str,
    max_width: f32,
    mut line_width: f32,
) -> Vec<String> {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in text.split_inclusive(' ') {
        let word_width = fonts.width(face, word, style.scale);
        if line_width + word_width > max_width && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            line_width = 0.0;
        }
        line.push_str(word);
        line_width += word_width;
    }
    lines.push(line);

    lines
}

/// Места кнопок окошка `rect` в ряду с верхом `top`. Тихие и опасная стоят от левого края,
/// остальные прижаты к правому.
fn button_rects(
    (style, fonts): (&UiStyle, &Fonts),
    dialog: &ModalDialog,
    rect: Rect,
    top: i32,
) -> Vec<Rect> {
    let mut out = super::DrawList::default();
    let painter = Painter {
        out: &mut out,
        style,
        fonts,
    };
    let gap = painter.scaled(BUTTON_GAP);
    let button_rect = |index: usize, left: f32| {
        let (label, kind) = dialog.buttons[index];
        let (height, width) = match kind.is_left() {
            true => {
                let label_width = painter.width(Face::Strong, label);
                (BUTTON_SMALL, label_width + 2.0 * QUIET_PAD * style.scale.ui)
            }
            false => {
                let key = enter_key(dialog, index);
                (BUTTON, painter.solid_width(BUTTON, (None, label, key)))
            }
        };

        Rect {
            left,
            top: top + painter.scaled((BUTTON - height) / 2.0) as i32,
            width,
            height: style.scale.size(height),
        }
    };
    let count = dialog.buttons.len();
    let mut rects: Vec<Rect> = (0..count).map(|index| button_rect(index, 0.0)).collect();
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
    /// Рисует у правого края `right`, сколько строк добавлено и удалено; возвращает левый край.
    pub fn line_totals(
        &mut self,
        (added, deleted): (usize, usize),
        (right, top, height): (f32, i32, usize),
    ) -> f32 {
        let theme = &self.style.theme;
        let mut left = right;
        for (sign, count, color) in [('-', deleted, theme.deleted), ('+', added, theme.added)] {
            if count > 0 {
                let gap = if left < right { self.scaled(6.0) } else { 0.0 };
                let text = format!("{sign}{count}");
                left = self.row_aside((Face::Small, &text), (left - gap, top, height), color);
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

/// Сколько строк списка видно сразу самое большее.
pub const VISIBLE_ROWS: usize = 12;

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
    /// Ширина при масштабе 1.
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
    /// Верхняя видимая строка списка.
    pub first_row: usize,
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

    /// Номера видимых строк списка, когда их видно `page`.
    fn visible_rows(&self, page: usize) -> Range<usize> {
        let start = self.first_row.min(self.row_count().saturating_sub(page));

        start..(start + page).min(self.row_count())
    }

    /// Видимые строки с флажками и их номера.
    fn visible_checks(&self, page: usize) -> impl Iterator<Item = (usize, &Check<'_>)> {
        let rows = self.visible_rows(page);

        (self.checks.iter().enumerate())
            .skip(rows.start)
            .take(rows.len())
    }

    fn visible_files(&self, page: usize) -> &[ModalFile<'_>] {
        self.files.get(self.visible_rows(page)).unwrap_or_default()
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

    const TEXT: &str = "изменён на диске; во вкладке несохранённые правки, и их можно записать \
        поверх или взять текст с диска вместо них.";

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
            first_row: 0,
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
            first_row: 0,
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
        let first_row = layout.list_top + LIST_PAD as i32;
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
