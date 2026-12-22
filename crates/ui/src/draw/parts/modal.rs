//! Окошко посреди окна: шапка, пояснение с переносом, строки с флажками, ряд кнопок. Место
//! частей и то, что под указателем, - по той же раскладке, по которой оно нарисовано.

use super::{
    CHECK, FilledButton, FilledButtonKind, GhostButton, Painter, RowBackground, RowState, Surface,
};
use crate::{
    draw::{
        FILL_HOVER, Face, FloatingShape, Fonts, Icon, PixelRect, Rect, Size, UiStyle,
        canvas::blend,
        work_counts::{CountedLayout, count_layout},
    },
    keys::KeyAction,
};

/// Подпись имени на фоне: поля, высота, промежуток до пояснения.
const NAME_CHIP_PAD: f32 = 4.0;
const NAME_CHIP_HEIGHT: f32 = 18.0;
/// Промежутки за значком предупреждения и флажком, перед папкой; насколько подложка строки
/// шире её содержимого.
const SIGN_GAP: f32 = 8.0;
const DIR_GAP: f32 = 6.0;
const ROW_OUTSET: f32 = 8.0;

/// Место частей окошка.
#[derive(Clone, Debug, PartialEq)]
pub struct ModalLayout {
    pub rect: Rect,
    /// Сдвиг от места посреди после упора в края.
    pub shift: (f32, f32),
    /// Строки пояснения; первая - после подписи имени.
    lines: Vec<String>,
    /// Ширина подписи имени, ноль - её нет.
    chip: f32,
    list: i32,
    note: i32,
    buttons: Vec<Rect>,
}

impl ModalLayout {
    /// Окошко `dialog` в области `within`.
    pub fn new(
        (style, fonts): (&UiStyle, &Fonts),
        dialog: &ModalDialog,
        within: PixelRect,
    ) -> Self {
        count_layout(CountedLayout::Dialog);
        let (scale, ui) = (style.scale, style.scale.ui);
        let width = (dialog.width * ui)
            .min(within.width as f32 - 16.0 * ui)
            .max(0.0);
        let room = width - 2.0 * PAD_SIDE * ui;
        let chip = match dialog.name {
            "" => 0.0,
            name => fonts.width(Face::Mono, name, scale) + 2.0 * NAME_CHIP_PAD * ui,
        };
        let used = if chip > 0.0 {
            chip + NAME_CHIP_PAD * ui
        } else {
            0.0
        };
        let mut lines = wrap((style, fonts), dialog.text, room, used);
        if chip == 0.0 && dialog.text.is_empty() {
            lines.clear();
        }
        let mut height =
            (PAD_TOP + HEADER_HEIGHT + HEAD_GAP) * ui + lines.len() as f32 * BODY_LINE * ui;
        let list = height;
        if !dialog.checks.is_empty() {
            height += (LIST_GAP + 2.0 * LIST_PAD) * ui + dialog.checks.len() as f32 * ROW * ui;
        }
        let note = height + NOTE_GAP * ui;
        if !dialog.note.is_empty() {
            height += (NOTE_GAP + NOTE) * ui;
        }
        height += (FOOT_GAP + BUTTON + PAD_BOTTOM) * ui;
        let middle = Rect {
            left: ((within.width as f32 - width) / 2.0).max(0.0),
            top: ((within.height as f32 - height) / 3.0).max(0.0) as i32,
            width,
            height: height as usize,
        };
        let (rect, shift) = clamp_shifted(middle, dialog.shift, (within.width, within.height));
        let foot = rect.top + (height - (PAD_BOTTOM + BUTTON) * ui) as i32;

        ModalLayout {
            rect,
            shift,
            lines,
            chip,
            list: rect.top + (list + LIST_GAP * ui) as i32,
            note: rect.top + note as i32,
            buttons: buttons((style, fonts), dialog, rect, foot),
        }
    }

    fn head(&self, painter: &Painter) -> (i32, usize) {
        (
            self.rect.top + painter.scaled(PAD_TOP) as i32,
            painter.style.scale.size(HEADER_HEIGHT),
        )
    }

    fn close(&self, painter: &Painter) -> Rect {
        let (top, height) = self.head(painter);

        Rect {
            left: self.rect.right() - painter.scaled(PAD_SIDE - 4.0 + HEADER_HEIGHT),
            top,
            width: painter.scaled(HEADER_HEIGHT),
            height,
        }
    }

    /// Подложка строки `row` с флажком.
    fn check(&self, painter: &Painter, row: usize) -> Rect {
        let (pad, height) = (painter.scaled(LIST_PAD), painter.style.scale.size(ROW));
        let width = self.rect.width - painter.scaled(2.0 * PAD_SIDE);

        Rect {
            left: self.rect.left + painter.scaled(PAD_SIDE) + pad - painter.scaled(ROW_OUTSET),
            top: self.list + pad as i32 + (row * height) as i32,
            width: width - 2.0 * pad + painter.scaled(2.0 * ROW_OUTSET),
            height,
        }
    }

    /// Что под точкой `at`; `painter` - чем окошко нарисовано.
    pub fn under(
        &self,
        painter: &Painter,
        dialog: &ModalDialog,
        at: (f64, f64),
    ) -> Option<ModalSpot> {
        if let Some(button) = self.buttons.iter().position(|it| it.contains(at)) {
            return Some(ModalSpot::Button(button));
        }
        let mut rows = 0..dialog.checks.len();
        if let Some(row) = rows.find(|&row| self.check(painter, row).contains(at)) {
            return Some(ModalSpot::Check(row));
        }
        if dialog.close && self.close(painter).contains(at) {
            return Some(ModalSpot::Close);
        }
        let (top, height) = self.head(painter);
        let state = Rect {
            height: (top - self.rect.top) as usize + height,
            ..self.rect
        };

        state.contains(at).then_some(ModalSpot::Head)
    }

    /// Рисует окошко и затемнение вокруг; `hovered` - что под указателем.
    pub fn paint(&self, painter: &mut Painter, dialog: &ModalDialog, hovered: Option<ModalSpot>) {
        painter.scrim(self.rect, FloatingShape::Dialog);
        painter.float(self.rect, FloatingShape::Dialog);
        self.paint_head(painter, dialog, hovered == Some(ModalSpot::Close));
        self.paint_text(painter, dialog);
        if !dialog.checks.is_empty() {
            self.paint_checks(painter, dialog, hovered);
        }
        if !dialog.note.is_empty() {
            let (scale, theme) = (painter.style.scale, &painter.style.theme);
            let top = scale.centered(Face::Caption, self.note, scale.size(NOTE));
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
        let (top, height) = self.head(painter);
        let mut x = self.rect.left + painter.scaled(PAD_SIDE);
        if dialog.warning {
            painter.icon(Icon::Warning, Size::S16, (x, top, height), theme.warning);
            x += scale.icon(Size::S16) + painter.scaled(SIGN_GAP);
        }
        let at = (x, scale.centered(Face::Dialog, top, height));
        painter.write(Face::Dialog, dialog.title, at, theme.text);
        if dialog.close {
            let ghost = GhostButton {
                rect: self.close(painter),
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
        let (top, height) = self.head(painter);
        let x = self.rect.left + painter.scaled(PAD_SIDE);
        let line = scale.size(BODY_LINE);
        let body = top + (height as f32 + painter.scaled(HEAD_GAP)) as i32;
        let mut from = x;
        if self.chip > 0.0 {
            let tall = scale.size(NAME_CHIP_HEIGHT);
            let top = body + (line as i32 - tall as i32) / 2;
            let fill = blend(theme.raised, theme.text, FILL_HOVER);
            painter
                .out
                .round((x, x + self.chip), (top, tall), painter.scaled(4.0), fill);
            let at = (
                x + painter.scaled(NAME_CHIP_PAD),
                scale.centered(Face::Mono, body, line),
            );
            painter.write(Face::Mono, dialog.name, at, theme.text);
            from = x + self.chip + painter.scaled(NAME_CHIP_PAD);
        }
        for (index, text) in self.lines.iter().enumerate() {
            let y = scale.centered(Face::Body, body + (index * line) as i32, line);
            let left = if index == 0 { from } else { x };
            painter.write(Face::Body, text.trim_end(), (left, y), theme.muted);
        }
    }

    fn paint_checks(
        &self,
        painter: &mut Painter,
        dialog: &ModalDialog,
        hovered_spot: Option<ModalSpot>,
    ) {
        let (theme, scale) = (&painter.style.theme, painter.style.scale);
        let (x, pad) = (
            self.rect.left + painter.scaled(PAD_SIDE),
            painter.scaled(LIST_PAD),
        );
        let width = self.rect.width - painter.scaled(2.0 * PAD_SIDE);
        let height = dialog.checks.len() * scale.size(ROW) + 2 * pad as usize;
        let ring = (painter.scaled(10.0), 1.0);
        let place = (self.list, height);
        painter.bordered_rect((x, x + width), place, ring, (theme.hair, theme.inset));
        for (index, item) in dialog.checks.iter().enumerate() {
            let rect = self.check(painter, index);
            let selected = dialog.focus == Focus::Row(index);
            let hovered = hovered_spot == Some(ModalSpot::Check(index));
            let ink = painter.row(RowBackground {
                rect,
                mark: if selected {
                    RowState::Selected
                } else {
                    RowState::Plain
                },
                hovered,
                surface: Surface::Inset,
            });
            let side = scale.size(CHECK);
            let corner = (x + pad, rect.top + (rect.height as i32 - side as i32) / 2);
            painter.check_box(corner, (item.on, hovered), ink.fill);
            let left = corner.0 + side as f32 + painter.scaled(SIGN_GAP);
            let at = (left, scale.centered(Face::Body, rect.top, rect.height));
            let left = left
                + painter.write(Face::Body, item.name, at, theme.text)
                + painter.scaled(DIR_GAP);
            let fits = left + painter.width(Face::Caption, item.dir) <= x + width - pad;
            if !item.dir.is_empty() && fits {
                let at = (left, scale.centered(Face::Caption, rect.top, rect.height));
                painter.write(Face::Caption, item.dir, at, ink.faint);
            }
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
        let (rect, (label, role)) = (self.buttons[index], dialog.buttons[index]);
        let focus = dialog.focus == Focus::Button(index);
        let kind = match role {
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
                let color = if role == ButtonKind::Danger {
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
            kind,
            surface: theme.raised,
            hovered,
            disabled: false,
            focus,
            icon: None,
            label,
            key: enter(dialog, index),
        });
    }
}

/// Клавиша на кнопке `index`: Enter на основной, когда она выбрана.
fn enter(dialog: &ModalDialog, index: usize) -> Option<KeyAction> {
    let primary = dialog.buttons[index].1 == ButtonKind::Primary;

    (primary && dialog.focus == Focus::Button(index)).then_some(KeyAction::ListAccept)
}

/// Текст `text` строками не шире `room`; в первой уже занято `used`.
fn wrap((style, fonts): (&UiStyle, &Fonts), text: &str, room: f32, mut used: f32) -> Vec<String> {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in text.split_inclusive(' ') {
        let wide = fonts.width(Face::Body, word, style.scale);
        if used + wide > room && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            used = 0.0;
        }
        line.push_str(word);
        used += wide;
    }
    lines.push(line);

    lines
}

/// Места кнопок окошка `rect` в ряду с верхом `foot`: тихие и опасная - от левого края,
/// остальные прижаты к правому.
fn buttons(
    (style, fonts): (&UiStyle, &Fonts),
    dialog: &ModalDialog,
    rect: Rect,
    foot: i32,
) -> Vec<Rect> {
    let mut out = super::DrawList::default();
    let painter = Painter {
        out: &mut out,
        style,
        fonts,
    };
    let gap = painter.scaled(BUTTON_GAP);
    let place = |index: usize, left: f32| {
        let (label, role) = dialog.buttons[index];
        let (tall, width) = match role.is_left() {
            true => {
                let text = painter.width(Face::Strong, label);
                (BUTTON_SMALL, text + 2.0 * QUIET_PAD * style.scale.ui)
            }
            false => {
                let key = enter(dialog, index);
                (BUTTON, painter.solid_width(BUTTON, (None, label, key)))
            }
        };

        Rect {
            left,
            top: foot + painter.scaled((BUTTON - tall) / 2.0) as i32,
            width,
            height: style.scale.size(tall),
        }
    };
    let count = dialog.buttons.len();
    let mut places: Vec<Rect> = (0..count).map(|index| place(index, 0.0)).collect();
    let side = |index: usize| dialog.buttons[index].1.is_left();
    let mut from = rect.left + painter.scaled(PAD_SIDE);
    for index in (0..count).filter(|&index| side(index)) {
        places[index].left = from;
        from += places[index].width + gap;
    }
    let mut to = rect.right() - painter.scaled(PAD_SIDE);
    for index in (0..count).rev().filter(|&index| !side(index)) {
        places[index].left = to - places[index].width;
        to -= places[index].width + gap;
    }

    places
}

/// Размеры доски при масштабе 1: поля 20/24/16, шапка 24, промежутки 8, 12 и 20, строка
/// пояснения 20, строки списка 24 с полями 12, кнопки 32 (тихие 28) с полями 16 (12) через 8.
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
    /// Залитая, справа; клавиша Enter на ней, когда она выбрана (`pc-btn-primary`).
    Primary,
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

/// Место в окошке для карты кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModalSpot {
    Button(usize),
    /// Строка списка с флажком.
    Check(usize),
    /// Кнопка закрытия в шапке.
    Close,
    /// Шапка: за неё окошко тянут.
    Head,
}

/// Строка списка: имя файла, каталог приглушённо, флажок.
pub struct Check<'a> {
    pub name: &'a str,
    pub dir: &'a str,
    pub on: bool,
}

/// Окошко для отрисовки.
pub struct ModalDialog<'a> {
    /// Ширина при масштабе 1.
    pub width: f32,
    /// Значок предупреждения перед заголовком.
    pub warning: bool,
    pub title: &'a str,
    /// Есть кнопка закрытия: окошко закрывается и по Esc.
    pub close: bool,
    /// Имя файла подписью на фоне кода в начале пояснения; пустое - без подписи.
    pub name: &'a str,
    pub text: &'a str,
    pub checks: &'a [Check<'a>],
    /// Подпись под списком приглушённо; пустая - без неё.
    pub note: &'a str,
    pub buttons: &'a [(&'a str, ButtonKind)],
    pub focus: Focus,
    /// Сдвиг от места посреди окна, в пикселях.
    pub shift: (f32, f32),
}

/// Место окна `rect`, сдвинутого на `shift` и не выходящего за область `width` на `height`,
/// и сдвиг после упора в края.
pub(crate) fn clamp_shifted(
    rect: Rect,
    shift: (f32, f32),
    (width, height): (usize, usize),
) -> (Rect, (f32, f32)) {
    let left = (rect.left + shift.0).clamp(0.0, (width as f32 - rect.width).max(0.0));
    let most = (height as i32 - rect.height as i32).max(0);
    let top = (rect.top + shift.1.round() as i32).clamp(0, most);
    let shift = (left - rect.left, (top - rect.top) as f32);

    (Rect { left, top, ..rect }, shift)
}

#[cfg(test)]
mod tests {
    use super::super::tests::SIZE;
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList};

    fn whole() -> PixelRect {
        PixelRect {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
        }
    }

    const TEXT: &str = "изменён на диске; во вкладке несохранённые правки, и их можно записать \
        поверх или взять текст с диска вместо них.";

    fn usual<'a>(buttons: &'a [(&'a str, ButtonKind)]) -> ModalDialog<'a> {
        ModalDialog {
            width: 380.0,
            warning: true,
            title: "Файл изменён",
            close: true,
            name: "a.php",
            text: TEXT,
            checks: &[],
            note: "",
            buttons,
            focus: Focus::Button(1),
            shift: (0.0, 0.0),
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
        let checks = [true, false].map(|on| Check {
            name: "a.php",
            dir: "",
            on,
        });
        let buttons = [("Нет", ButtonKind::Danger), ("Да", ButtonKind::Primary)];
        let dialog = ModalDialog {
            checks: &checks,
            ..usual(&buttons)
        };
        let rect = PixelRect {
            width: 1000,
            height: 700,
            ..whole()
        };
        let place = ModalLayout::new((&DEFAULT_STYLE, &fonts), &dialog, rect);
        let Rect { left, top, .. } = place.rect;
        let under = |x: f32, y: i32| place.under(&painter, &dialog, (f64::from(x), f64::from(y)));
        assert_eq!(under(left + 60.0, top + 5), Some(ModalSpot::Head));
        assert_eq!(under(left + 60.0, top + 44), None, "пояснение");
        assert_eq!(under(left + 350.0, top + 30), Some(ModalSpot::Close));
        let row = place.list + LIST_PAD as i32;
        assert_eq!(under(left + 60.0, row), Some(ModalSpot::Check(0)));
        assert_eq!(under(left + 60.0, row + 47), Some(ModalSpot::Check(1)));
        assert_eq!(under(left + 60.0, row + 48), None);
        for (at, button) in place.buttons.iter().enumerate() {
            let hit = under(button.left + 1.0, button.top + 1);
            assert_eq!(hit, Some(ModalSpot::Button(at)));
        }
        assert_eq!(under(left - 1.0, top + 5), None);
        // Без крестика на его месте - шапка.
        let bare = ModalDialog {
            close: false,
            ..usual(&buttons)
        };
        let at = (f64::from(left + 350.0), f64::from(top + 30));
        assert_eq!(place.under(&painter, &bare, at), Some(ModalSpot::Head));
    }
}
