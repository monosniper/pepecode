//! Окошко посреди окна: шапка, пояснение с переносом, строки с флажками, ряд кнопок. Место
//! частей и то, что под указателем, - по той же раскладке, по которой оно нарисовано.

use super::{CHECK, Fill, Ghost, Mark, Pen, Row, Solid, Surface};
use crate::{
    draw::base::{
        Dialog, FILL_HOVER, Focus, ModalSpot, Role, blend,
        chrome::modal::{
            BODY_LINE, BUTTON, BUTTON_GAP, BUTTON_SMALL, FOOT_GAP, HEAD, HEAD_GAP, LIST_GAP,
            LIST_PAD, NOTE, NOTE_GAP, PAD_BOTTOM, PAD_SIDE, PAD_TOP, QUIET_PAD, ROW, moved,
        },
    },
    draw::{Area, Elevation, Face, Fonts, Icon, Look, Rect, Size},
    keys::Act,
};

/// Плашка имени: поля, высота, промежуток до пояснения.
const CHIP_PAD: f32 = 4.0;
const CHIP: f32 = 18.0;
/// Промежутки за значком предупреждения и флажком, перед папкой; насколько подложка строки
/// шире её содержимого.
const SIGN_GAP: f32 = 8.0;
const DIR_GAP: f32 = 6.0;
const ROW_OUT: f32 = 8.0;

/// Место частей окошка.
#[derive(Clone, Debug, PartialEq)]
pub struct ModalPlace {
    pub rect: Rect,
    /// Сдвиг от места посреди после упора в края.
    pub shift: (f32, f32),
    /// Строки пояснения; первая - после плашки имени.
    lines: Vec<String>,
    /// Ширина плашки имени, ноль - её нет.
    chip: f32,
    list: i32,
    note: i32,
    buttons: Vec<Rect>,
}

impl ModalPlace {
    /// Окошко `dialog` в области `area`.
    pub fn new((look, fonts): (&Look, &Fonts), dialog: &Dialog, area: Area) -> Self {
        let (scale, ui) = (look.scale, look.scale.ui);
        let width = (dialog.width * ui)
            .min(area.width as f32 - 16.0 * ui)
            .max(0.0);
        let room = width - 2.0 * PAD_SIDE * ui;
        let chip = match dialog.name {
            "" => 0.0,
            name => fonts.width(Face::Mono, name, scale) + 2.0 * CHIP_PAD * ui,
        };
        let used = if chip > 0.0 {
            chip + CHIP_PAD * ui
        } else {
            0.0
        };
        let mut lines = wrap((look, fonts), dialog.text, room, used);
        if chip == 0.0 && dialog.text.is_empty() {
            lines.clear();
        }
        let mut height = (PAD_TOP + HEAD + HEAD_GAP) * ui + lines.len() as f32 * BODY_LINE * ui;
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
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: ((area.height as f32 - height) / 3.0).max(0.0) as i32,
            width,
            height: height as usize,
        };
        let (rect, shift) = moved(middle, dialog.shift, (area.width, area.height));
        let foot = rect.top + (height - (PAD_BOTTOM + BUTTON) * ui) as i32;

        ModalPlace {
            rect,
            shift,
            lines,
            chip,
            list: rect.top + (list + LIST_GAP * ui) as i32,
            note: rect.top + note as i32,
            buttons: buttons((look, fonts), dialog, rect, foot),
        }
    }

    fn head(&self, pen: &Pen) -> (i32, usize) {
        (
            self.rect.top + pen.ui(PAD_TOP) as i32,
            pen.look.scale.size(HEAD),
        )
    }

    fn close(&self, pen: &Pen) -> Rect {
        let (top, height) = self.head(pen);

        Rect {
            left: self.rect.right() - pen.ui(PAD_SIDE - 4.0 + HEAD),
            top,
            width: pen.ui(HEAD),
            height,
        }
    }

    /// Подложка строки `row` с флажком.
    fn check(&self, pen: &Pen, row: usize) -> Rect {
        let (pad, height) = (pen.ui(LIST_PAD), pen.look.scale.size(ROW));
        let width = self.rect.width - pen.ui(2.0 * PAD_SIDE);

        Rect {
            left: self.rect.left + pen.ui(PAD_SIDE) + pad - pen.ui(ROW_OUT),
            top: self.list + pad as i32 + (row * height) as i32,
            width: width - 2.0 * pad + pen.ui(2.0 * ROW_OUT),
            height,
        }
    }

    /// Что под точкой `at`; `pen` - чем окошко нарисовано.
    pub fn under(&self, pen: &Pen, dialog: &Dialog, at: (f64, f64)) -> Option<ModalSpot> {
        if let Some(button) = self.buttons.iter().position(|it| it.contains(at)) {
            return Some(ModalSpot::Button(button));
        }
        let mut rows = 0..dialog.checks.len();
        if let Some(row) = rows.find(|&row| self.check(pen, row).contains(at)) {
            return Some(ModalSpot::Check(row));
        }
        if dialog.close && self.close(pen).contains(at) {
            return Some(ModalSpot::Close);
        }
        let (top, height) = self.head(pen);
        let grip = Rect {
            height: (top - self.rect.top) as usize + height,
            ..self.rect
        };

        grip.contains(at).then_some(ModalSpot::Head)
    }

    /// Рисует окошко и затемнение вокруг; `lit` - что под указателем.
    pub fn paint(&self, pen: &mut Pen, dialog: &Dialog, lit: Option<ModalSpot>) {
        pen.scrim(self.rect, Elevation::High);
        pen.float(self.rect, Elevation::High);
        self.paint_head(pen, dialog, lit == Some(ModalSpot::Close));
        self.paint_text(pen, dialog);
        if !dialog.checks.is_empty() {
            self.paint_checks(pen, dialog, lit);
        }
        if !dialog.note.is_empty() {
            let (scale, theme) = (pen.look.scale, &pen.look.theme);
            let top = scale.centered(Face::Caption, self.note, scale.size(NOTE));
            let at = (self.rect.left + pen.ui(PAD_SIDE), top);
            pen.write(Face::Caption, dialog.note, at, theme.dim);
        }
        for index in 0..self.buttons.len() {
            self.paint_button(pen, dialog, index, lit == Some(ModalSpot::Button(index)));
        }
    }

    fn paint_head(&self, pen: &mut Pen, dialog: &Dialog, lit: bool) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (top, height) = self.head(pen);
        let mut x = self.rect.left + pen.ui(PAD_SIDE);
        if dialog.warning {
            pen.icon(Icon::Warning, Size::S16, (x, top, height), theme.warning);
            x += scale.icon(Size::S16) + pen.ui(SIGN_GAP);
        }
        let at = (x, scale.centered(Face::Dialog, top, height));
        pen.write(Face::Dialog, dialog.title, at, theme.text);
        if dialog.close {
            let ghost = Ghost {
                rect: self.close(pen),
                radius: 4.0,
                surface: theme.raised,
                lit,
                on: false,
                disabled: false,
            };
            pen.icon_button((Icon::X, theme.dim), ghost);
        }
    }

    fn paint_text(&self, pen: &mut Pen, dialog: &Dialog) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (top, height) = self.head(pen);
        let x = self.rect.left + pen.ui(PAD_SIDE);
        let line = scale.size(BODY_LINE);
        let body = top + (height as f32 + pen.ui(HEAD_GAP)) as i32;
        let mut from = x;
        if self.chip > 0.0 {
            let tall = scale.size(CHIP);
            let top = body + (line as i32 - tall as i32) / 2;
            let fill = blend(theme.raised, theme.text, FILL_HOVER);
            pen.out
                .round((x, x + self.chip), (top, tall), pen.ui(4.0), fill);
            let at = (x + pen.ui(CHIP_PAD), scale.centered(Face::Mono, body, line));
            pen.write(Face::Mono, dialog.name, at, theme.text);
            from = x + self.chip + pen.ui(CHIP_PAD);
        }
        for (index, text) in self.lines.iter().enumerate() {
            let y = scale.centered(Face::Body, body + (index * line) as i32, line);
            let left = if index == 0 { from } else { x };
            pen.write(Face::Body, text.trim_end(), (left, y), theme.muted);
        }
    }

    fn paint_checks(&self, pen: &mut Pen, dialog: &Dialog, lit: Option<ModalSpot>) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (x, pad) = (self.rect.left + pen.ui(PAD_SIDE), pen.ui(LIST_PAD));
        let width = self.rect.width - pen.ui(2.0 * PAD_SIDE);
        let height = dialog.checks.len() * scale.size(ROW) + 2 * pad as usize;
        let ring = (pen.ui(10.0), 1.0);
        let place = (self.list, height);
        pen.ringed((x, x + width), place, ring, (theme.hair, theme.inset));
        for (index, item) in dialog.checks.iter().enumerate() {
            let rect = self.check(pen, index);
            let picked = dialog.focus == Focus::Row(index);
            let lit = lit == Some(ModalSpot::Check(index));
            let ink = pen.row(Row {
                rect,
                mark: if picked { Mark::Picked } else { Mark::Plain },
                lit,
                under: Surface::Inset,
            });
            let side = scale.size(CHECK);
            let corner = (x + pad, rect.top + (rect.height as i32 - side as i32) / 2);
            pen.check_box(corner, (item.on, lit), ink.fill);
            let left = corner.0 + side as f32 + pen.ui(SIGN_GAP);
            let at = (left, scale.centered(Face::Body, rect.top, rect.height));
            let left = left + pen.write(Face::Body, item.name, at, theme.text) + pen.ui(DIR_GAP);
            let fits = left + pen.width(Face::Caption, item.dir) <= x + width - pad;
            if !item.dir.is_empty() && fits {
                let at = (left, scale.centered(Face::Caption, rect.top, rect.height));
                pen.write(Face::Caption, item.dir, at, ink.faint);
            }
        }
    }

    fn paint_button(&self, pen: &mut Pen, dialog: &Dialog, index: usize, lit: bool) {
        let (theme, scale) = (&pen.look.theme, pen.look.scale);
        let (rect, (label, role)) = (self.buttons[index], dialog.buttons[index]);
        let focus = dialog.focus == Focus::Button(index);
        let kind = match role {
            Role::Quiet | Role::Danger => {
                if focus {
                    pen.focus_ring(rect, pen.ui(6.0), theme.raised);
                }
                let ghost = Ghost {
                    rect,
                    radius: 6.0,
                    surface: theme.raised,
                    lit,
                    on: false,
                    disabled: false,
                };
                pen.ghost(ghost, theme.text);
                let color = if role == Role::Danger {
                    theme.error
                } else {
                    theme.text
                };
                let top = scale.centered(Face::Strong, rect.top, rect.height);
                let at = (rect.left + pen.ui(QUIET_PAD), top);
                pen.write(Face::Strong, label, at, color);
                return;
            }
            Role::Secondary => Fill::Secondary,
            Role::Primary => Fill::Primary,
        };
        pen.solid(Solid {
            rect,
            kind,
            surface: theme.raised,
            lit,
            disabled: false,
            focus,
            sign: None,
            label,
            key: enter(dialog, index),
        });
    }
}

/// Клавиша на кнопке `index`: Enter на основной, когда она выбрана.
fn enter(dialog: &Dialog, index: usize) -> Option<Act> {
    let primary = dialog.buttons[index].1 == Role::Primary;

    (primary && dialog.focus == Focus::Button(index)).then_some(Act::ListAccept)
}

/// Текст `text` строками не шире `room`; в первой уже занято `used`.
fn wrap((look, fonts): (&Look, &Fonts), text: &str, room: f32, mut used: f32) -> Vec<String> {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in text.split_inclusive(' ') {
        let wide = fonts.width(Face::Body, word, look.scale);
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
fn buttons((look, fonts): (&Look, &Fonts), dialog: &Dialog, rect: Rect, foot: i32) -> Vec<Rect> {
    let mut out = super::Display::default();
    let pen = Pen {
        out: &mut out,
        look,
        fonts,
    };
    let gap = pen.ui(BUTTON_GAP);
    let place = |index: usize, left: f32| {
        let (label, role) = dialog.buttons[index];
        let (tall, width) = match role.left() {
            true => {
                let text = pen.width(Face::Strong, label);
                (BUTTON_SMALL, text + 2.0 * QUIET_PAD * look.scale.ui)
            }
            false => {
                let key = enter(dialog, index);
                (BUTTON, pen.solid_width(BUTTON, (None, label, key)))
            }
        };

        Rect {
            left,
            top: foot + pen.ui((BUTTON - tall) / 2.0) as i32,
            width,
            height: look.scale.size(tall),
        }
    };
    let count = dialog.buttons.len();
    let mut places: Vec<Rect> = (0..count).map(|index| place(index, 0.0)).collect();
    let side = |index: usize| dialog.buttons[index].1.left();
    let mut from = rect.left + pen.ui(PAD_SIDE);
    for index in (0..count).filter(|&index| side(index)) {
        places[index].left = from;
        from += places[index].width + gap;
    }
    let mut to = rect.right() - pen.ui(PAD_SIDE);
    for index in (0..count).rev().filter(|&index| !side(index)) {
        places[index].left = to - places[index].width;
        to -= places[index].width + gap;
    }

    places
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SIZE, same};
    use super::*;
    use crate::{
        draw::base::{Check, Target},
        draw::{Display, USUAL},
    };

    fn whole() -> Area {
        Area {
            left: 0,
            top: 0,
            width: SIZE.0,
            height: SIZE.1,
        }
    }

    const TEXT: &str = "изменён на диске; во вкладке несохранённые правки, и их можно записать \
        поверх или взять текст с диска вместо них.";

    fn usual<'a>(buttons: &'a [(&'a str, Role)]) -> Dialog<'a> {
        Dialog {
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

    fn check(dialog: &Dialog, spots: &[Option<ModalSpot>]) {
        for &lit in spots {
            same(
                |painter, canvas, ui| {
                    painter.hover(lit.map_or(Target::Nothing, Target::Modal));
                    let shift = painter.modal(canvas, ui, dialog);
                    canvas.fill(0.0, shift.0.abs(), 0, 1, shift.1.abs() as u32);
                },
                |pen| {
                    let place = ModalPlace::new((pen.look, pen.fonts), dialog, whole());
                    place.paint(pen, dialog, lit);
                    let shift = place.shift;
                    pen.out
                        .fill((0.0, shift.0.abs()), 0, 1, shift.1.abs() as u32);
                },
            );
        }
    }

    #[test]
    fn dialogs_are_drawn_as_by_the_painter() {
        let two = [("Записать мои", Role::Quiet), ("Взять", Role::Primary)];
        let button = |at| Some(ModalSpot::Button(at));
        let dialog = usual(&two);
        check(
            &dialog,
            &[None, button(0), button(1), Some(ModalSpot::Close)],
        );
        let bare = Dialog {
            warning: false,
            close: false,
            name: "",
            text: "",
            focus: Focus::Button(0),
            ..dialog
        };
        check(&bare, &[None]);
        let shifted = Dialog {
            text: "уйдёт",
            shift: (-15.0, 8.0),
            ..dialog
        };
        check(&shifted, &[None]);
        let beyond = Dialog {
            shift: (900.0, -900.0),
            ..shifted
        };
        check(&beyond, &[None]);
    }

    #[test]
    fn checks_are_drawn_as_by_the_painter() {
        let row = |name, dir, on| Check { name, dir, on };
        let checks = [row("a.php", "app", true), row("b.php", TEXT, false)];
        let three = [
            ("Нет", Role::Danger),
            ("Отменить", Role::Secondary),
            ("Да", Role::Primary),
        ];
        for focus in [Focus::Row(1), Focus::Button(2), Focus::Button(1)] {
            let dialog = Dialog {
                text: "пропадут",
                name: "",
                checks: &checks,
                note: if focus == Focus::Row(1) {
                    "Tab - к кнопке"
                } else {
                    ""
                },
                focus,
                ..usual(&three)
            };
            let spots = [
                None,
                Some(ModalSpot::Check(0)),
                Some(ModalSpot::Button(0)),
                Some(ModalSpot::Button(1)),
            ];
            check(&dialog, &spots);
        }
    }

    #[test]
    fn point_hits_what_is_drawn_there() {
        let (fonts, mut out) = (Fonts::new(), Display::default());
        let pen = Pen {
            out: &mut out,
            look: &USUAL,
            fonts: &fonts,
        };
        let checks = [true, false].map(|on| Check {
            name: "a.php",
            dir: "",
            on,
        });
        let buttons = [("Нет", Role::Danger), ("Да", Role::Primary)];
        let dialog = Dialog {
            checks: &checks,
            ..usual(&buttons)
        };
        let area = Area {
            width: 1000,
            height: 700,
            ..whole()
        };
        let place = ModalPlace::new((&USUAL, &fonts), &dialog, area);
        let Rect { left, top, .. } = place.rect;
        let under = |x: f32, y: i32| place.under(&pen, &dialog, (f64::from(x), f64::from(y)));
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
        let bare = Dialog {
            close: false,
            ..usual(&buttons)
        };
        let at = (f64::from(left + 350.0), f64::from(top + 30));
        assert_eq!(place.under(&pen, &bare, at), Some(ModalSpot::Head));
    }
}
