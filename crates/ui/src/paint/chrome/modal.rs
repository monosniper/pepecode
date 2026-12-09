//! Модальное окошко посреди окна по ДС (`pc-modal`): затемнение, поднятое окно с тенью e2,
//! значок, заголовок 16/22 и кнопка закрытия, пояснение 13/20 с переносом по измеренной ширине
//! (первой строкой может идти имя файла плашкой кода), список файлов с флажками, подпись и ряд
//! кнопок: тихие и опасная слева, вторичная и основная справа, выбранная клавишами - в кольце.

use crate::paint::{
    FILL_HOVER, Face, Painter, Rect,
    kit::{
        self, Area, Canvas, Fill, Ghost, Icon, Layer, Lift, ListRow, Mark, Size, Solid, Target,
        Under, blend,
    },
    size,
};

/// Размеры доски при масштабе 1: поля 20/24/16, шапка 24, промежутки 8, 12 и 20, строка
/// пояснения 20, строки списка 24 с полями 12, кнопки 32 (тихие 28) с полями 16 (12) через 8.
const PAD_TOP: f32 = 20.0;
const PAD_SIDE: f32 = 24.0;
const PAD_BOTTOM: f32 = 16.0;
const HEAD: f32 = 24.0;
const HEAD_GAP: f32 = 8.0;
const BODY_LINE: f32 = 20.0;
const LIST_GAP: f32 = 12.0;
const LIST_PAD: f32 = 12.0;
const ROW: f32 = 24.0;
const CHECK: f32 = 16.0;
const NOTE_GAP: f32 = 8.0;
const NOTE: f32 = 16.0;
const FOOT_GAP: f32 = 20.0;
const BUTTON: f32 = 32.0;
const BUTTON_SMALL: f32 = 28.0;
const BUTTON_GAP: f32 = 8.0;
const QUIET_PAD: f32 = 12.0;

/// Вид кнопки окошка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// Без подложки, слева (`pc-btn-quiet`).
    Quiet,
    /// Без подложки, красная надпись, слева (`pc-btn-danger-quiet`).
    Danger,
    /// С рамкой, справа (`pc-btn-secondary`).
    Secondary,
    /// Залитая, справа; клавиша Enter на ней, когда она выбрана (`pc-btn-primary`).
    Primary,
}

impl Role {
    fn left(self) -> bool {
        matches!(self, Role::Quiet | Role::Danger)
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
pub struct Dialog<'a> {
    /// Ширина при масштабе 1.
    pub width: f32,
    /// Значок предупреждения перед заголовком.
    pub warning: bool,
    pub title: &'a str,
    /// Есть кнопка закрытия: окошко закрывается и по Esc.
    pub close: bool,
    /// Имя файла плашкой кода в начале пояснения; пустое - без плашки.
    pub name: &'a str,
    pub text: &'a str,
    pub checks: &'a [Check<'a>],
    /// Подпись под списком приглушённо; пустая - без неё.
    pub note: &'a str,
    pub buttons: &'a [(&'a str, Role)],
    pub focus: Focus,
    /// Сдвиг от места посреди окна, в пикселях.
    pub shift: (f32, f32),
}

/// Место окна `rect`, сдвинутого на `shift` и не выходящего за область `width` на `height`,
/// и сдвиг после упора в края.
pub(crate) fn moved(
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

/// Где стоят части окошка.
struct Place {
    rect: Rect,
    /// Сдвиг после упора в края области.
    shift: (f32, f32),
    /// Строки пояснения: первая начинается после плашки имени.
    lines: Vec<String>,
    /// Ширина плашки имени, ноль - без неё.
    chip: f32,
    /// Верх рамки списка.
    list: i32,
    /// Верх подписи.
    note: i32,
    /// Место каждой кнопки.
    buttons: Vec<Rect>,
    /// Клавиша Enter на выбранной основной кнопке.
    enter: bool,
}

impl Painter {
    fn place(&mut self, scale: f32, dialog: &Dialog, area: Area) -> Place {
        let width = (dialog.width * scale)
            .min(area.width as f32 - 16.0 * scale)
            .max(0.0);
        let room = width - 2.0 * PAD_SIDE * scale;
        let chip = match dialog.name.is_empty() {
            true => 0.0,
            false => self.measure(Face::Mono, dialog.name, scale) + 8.0 * scale,
        };
        // Пояснение переносится по словам; первая строка - после плашки имени.
        let mut lines = vec![String::new()];
        let mut used = if chip > 0.0 { chip + 4.0 * scale } else { 0.0 };
        for word in dialog.text.split_inclusive(' ') {
            let wide = self.measure(Face::Body, word, scale);
            if used + wide > room && !lines.last().is_some_and(String::is_empty) {
                lines.push(String::new());
                used = 0.0;
            }
            lines.last_mut().expect("строк хотя бы одна").push_str(word);
            used += wide;
        }
        if chip == 0.0 && dialog.text.is_empty() {
            lines.clear();
        }
        let mut height =
            (PAD_TOP + HEAD + HEAD_GAP) * scale + lines.len() as f32 * BODY_LINE * scale;
        let list = height;
        if !dialog.checks.is_empty() {
            height +=
                (LIST_GAP + 2.0 * LIST_PAD) * scale + dialog.checks.len() as f32 * ROW * scale;
        }
        let note = height + NOTE_GAP * scale;
        if !dialog.note.is_empty() {
            height += (NOTE_GAP + NOTE) * scale;
        }
        height += (FOOT_GAP + BUTTON + PAD_BOTTOM) * scale;
        let middle = Rect {
            left: ((area.width as f32 - width) / 2.0).max(0.0),
            top: ((area.height as f32 - height) / 3.0).max(0.0) as i32,
            width,
            height: height as usize,
        };
        let (rect, shift) = moved(middle, dialog.shift, (area.width, area.height));
        let (left, top) = (rect.left, rect.top);
        let foot = top + (height - (PAD_BOTTOM + BUTTON) * scale) as i32;
        let enter = matches!(dialog.focus, Focus::Button(index)
            if dialog.buttons.get(index).is_some_and(|(_, role)| *role == Role::Primary));
        let mut sizes: Vec<f32> = (dialog.buttons.iter().enumerate())
            .map(|(index, (label, role))| match role.left() {
                true => self.measure(Face::Strong, label, scale) + 2.0 * QUIET_PAD * scale,
                false => {
                    let key = enter && dialog.focus == Focus::Button(index);
                    let key = key.then_some("Enter");
                    self.solid_width(scale, BUTTON, (None, label, key))
                }
            })
            .collect();
        // Тихие и опасная - от левого края, остальные прижаты к правому.
        let mut places = vec![
            Rect {
                left: 0.0,
                top: foot,
                width: 0.0,
                height: 0
            };
            sizes.len()
        ];
        let mut from = left + PAD_SIDE * scale;
        let mut to = left + width - PAD_SIDE * scale;
        for (index, (_, role)) in dialog.buttons.iter().enumerate() {
            if role.left() {
                places[index].left = from;
                from += sizes[index] + BUTTON_GAP * scale;
            }
        }
        for (index, (_, role)) in dialog.buttons.iter().enumerate().rev() {
            if !role.left() {
                places[index].left = to - sizes[index];
                to -= sizes[index] + BUTTON_GAP * scale;
            }
        }
        for ((place, width), (_, role)) in
            places.iter_mut().zip(sizes.drain(..)).zip(dialog.buttons)
        {
            let tall = if role.left() { BUTTON_SMALL } else { BUTTON };
            place.width = width;
            place.height = size(tall, scale);
            place.top = foot + ((BUTTON - tall) / 2.0 * scale) as i32;
        }

        Place {
            rect,
            shift,
            lines,
            chip,
            list: top + (list + LIST_GAP * scale) as i32,
            note: top + note as i32,
            buttons: places,
            enter,
        }
    }

    /// Рисует окошко `dialog` над затемнённым холстом: под ним ничего не нажимается. Возвращает
    /// сдвиг после упора в края холста.
    /// В карте попаданий: шапка - `ModalSpot::Head` (`Drag`), крестик - `ModalSpot::Close`,
    /// кнопки - `ModalSpot::Button` с ролью по виду (`Primary`, `Secondary`, `Quiet`, `Danger`),
    /// все в `Target::Modal`.
    pub fn modal(&mut self, canvas: &mut Canvas, scale: f32, dialog: &Dialog) -> (f32, f32) {
        let theme = self.theme;
        let place = self.place(scale, dialog, canvas.area);
        let canvas = &mut canvas.above(Layer::Modal);
        self.backdrop(
            canvas,
            scale,
            place.rect,
            Target::Zone(crate::paint::Zone::Float),
        );
        self.float(canvas, scale, place.rect, Lift::High);
        let Rect {
            left, top, width, ..
        } = place.rect;
        let x = left + PAD_SIDE * scale;
        let head = top + (PAD_TOP * scale) as i32;
        let head_tall = size(HEAD, scale);
        let grip = Rect {
            left,
            top,
            width,
            height: (head - top) as usize + head_tall,
        };
        self.hit(
            canvas,
            grip,
            Target::Modal(ModalSpot::Head),
            kit::Role::Drag,
        );
        let mut title_left = x;
        if dialog.warning {
            let sign_top = Size::S16.top(head, head_tall, scale);
            self.icons.draw(
                canvas,
                scale,
                Icon::Warning,
                Size::S16,
                (x, sign_top),
                theme.warning,
            );
            title_left += Size::S16.width(scale) + 8.0 * scale;
        }
        let title_top = Face::Dialog.centered(head, head_tall, scale);
        let at = (title_left, title_top);
        self.write(canvas, scale, Face::Dialog, dialog.title, at, theme.text);
        if dialog.close {
            let ghost = Ghost {
                rect: Rect {
                    left: left + width - (PAD_SIDE - 4.0 + HEAD) * scale,
                    top: head,
                    width: HEAD * scale,
                    height: head_tall,
                },
                radius: 4.0,
                surface: theme.raised,
                target: Target::Modal(ModalSpot::Close),
                role: kit::Role::Button,
                disabled: false,
            };
            self.icon_button(canvas, scale, (Icon::X, theme.dim), ghost, false);
        }
        let line = size(BODY_LINE, scale);
        let body = head + (head_tall as f32 + HEAD_GAP * scale) as i32;
        if place.chip > 0.0 {
            let chip_top = body + (line as i32 - size(18.0, scale) as i32) / 2;
            let fill = blend(theme.raised, theme.text, FILL_HOVER);
            let span = (x, x + place.chip);
            canvas.round(span, chip_top, size(18.0, scale), 4.0 * scale, fill);
            let name_top = Face::Mono.centered(body, line, scale);
            let at = (x + 4.0 * scale, name_top);
            self.write(canvas, scale, Face::Mono, dialog.name, at, theme.text);
        }
        for (index, text) in place.lines.iter().enumerate() {
            let y = body + (index * line) as i32;
            let from = match index == 0 && place.chip > 0.0 {
                true => x + place.chip + 4.0 * scale,
                false => x,
            };
            let at = (from, Face::Body.centered(y, line, scale));
            self.write(canvas, scale, Face::Body, text.trim_end(), at, theme.muted);
        }
        if !dialog.checks.is_empty() {
            self.checks(
                canvas,
                scale,
                dialog,
                (x, place.list),
                width - 2.0 * PAD_SIDE * scale,
            );
        }
        if !dialog.note.is_empty() {
            let at = (
                x,
                Face::Caption.centered(place.note, size(NOTE, scale), scale),
            );
            self.write(canvas, scale, Face::Caption, dialog.note, at, theme.dim);
        }
        for (index, (rect, &(label, role))) in place.buttons.iter().zip(dialog.buttons).enumerate()
        {
            let target = Target::Modal(ModalSpot::Button(index));
            let focus = dialog.focus == Focus::Button(index);
            let kind = match role {
                Role::Quiet | Role::Danger => {
                    if focus {
                        self.focus_ring(canvas, scale, *rect, 6.0 * scale, theme.raised);
                    }
                    let ghost = Ghost {
                        rect: *rect,
                        radius: 6.0,
                        surface: theme.raised,
                        target,
                        role: kit::Role::Button,
                        disabled: false,
                    };
                    let color = self.ghost(canvas, scale, ghost, false, theme.text);
                    let color = if role == Role::Danger {
                        theme.error
                    } else {
                        color
                    };
                    let top = Face::Strong.centered(rect.top, rect.height, scale);
                    let at = (rect.left + QUIET_PAD * scale, top);
                    self.write(canvas, scale, Face::Strong, label, at, color);
                    continue;
                }
                Role::Secondary => Fill::Secondary,
                Role::Primary => Fill::Primary,
            };
            let solid = Solid {
                rect: *rect,
                kind,
                surface: theme.raised,
                target,
                disabled: false,
                focus,
                sign: None,
                label,
                key: (focus && place.enter && role == Role::Primary).then_some("Enter"),
            };
            self.solid(canvas, scale, solid);
        }

        place.shift
    }

    /// Список файлов с флажками в рамке (`rb-files`) с верхом `top` и шириной `width`.
    fn checks(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        dialog: &Dialog,
        (x, top): (f32, i32),
        width: f32,
    ) {
        let theme = self.theme;
        let pad = LIST_PAD * scale;
        let row = size(ROW, scale);
        let height = dialog.checks.len() * row + 2 * pad as usize;
        let span = (x, x + width);
        let ring = (10.0 * scale, 1.0);
        canvas.ringed(span, (top, height), ring, (theme.hair, theme.inset));
        let check = size(CHECK, scale);
        for (index, item) in dialog.checks.iter().enumerate() {
            let y = top + pad as i32 + (index * row) as i32;
            let rect = Rect {
                left: x + pad - 8.0 * scale,
                top: y,
                width: width - 2.0 * pad + 16.0 * scale,
                height: row,
            };
            let target = Target::Modal(ModalSpot::Check(index));
            let mark = match dialog.focus == Focus::Row(index) {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let line = ListRow {
                hit: rect,
                fill: rect,
                target,
                role: kit::Role::Toggle,
                mark,
                under: Under::Inset,
            };
            let ink = self.list_row(canvas, scale, line);
            let hovered = self.hover == target;
            let box_left = x + pad;
            let box_top = y + (row as i32 - check as i32) / 2;
            let span = (box_left, box_left + check as f32);
            if item.on {
                let fill = if hovered {
                    theme.primary_hover
                } else {
                    theme.primary
                };
                canvas.round(span, box_top, check, 4.0 * scale, fill);
                let sign = Size::S12.width(scale);
                let sign_left = box_left + (check as f32 - sign) / 2.0;
                let sign_top = Size::S12.top(box_top, check, scale);
                self.icons.draw(
                    canvas,
                    scale,
                    Icon::Check,
                    Size::S12,
                    (sign_left, sign_top),
                    theme.on_primary,
                );
            } else {
                let edge = if hovered { theme.dim } else { theme.control };
                let ring = (4.0 * scale, 1.0);
                canvas.ringed(span, (box_top, check), ring, (edge, ink.fill));
            }
            let text_left = box_left + check as f32 + 8.0 * scale;
            let text_top = Face::Body.centered(y, row, scale);
            let end = x + width - pad;
            let wrote = self.write(
                canvas,
                scale,
                Face::Body,
                item.name,
                (text_left, text_top),
                theme.text,
            );
            let dir_left = text_left + wrote + 6.0 * scale;
            if !item.dir.is_empty()
                && dir_left + self.measure(Face::Caption, item.dir, scale) <= end
            {
                let at = (dir_left, Face::Caption.centered(y, row, scale));
                self.write(canvas, scale, Face::Caption, item.dir, at, ink.faint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Area {
        Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 700,
        }
    }

    #[test]
    fn buttons_are_hit_where_they_are_drawn_and_text_wraps() {
        let mut painter = Painter::new();
        let long = "изменён на диске; во вкладке несохранённые правки, и их можно записать поверх или взять текст с диска вместо них.";
        let dialog = Dialog {
            width: 540.0,
            warning: true,
            title: "Файл изменён на диске",
            close: false,
            name: "SessionService.php",
            text: long,
            checks: &[],
            note: "",
            buttons: &[
                ("Взять с диска", Role::Quiet),
                ("Записать мои", Role::Primary),
            ],
            focus: Focus::Button(1),
            shift: (0.0, 0.0),
        };
        let place = painter.place(1.0, &dialog, area());
        assert!(place.lines.len() >= 2);
        assert_eq!(place.rect.width, 540.0);
        // Основная прижата к правому краю, тихая - к левому.
        let primary = place.buttons[1];
        assert_eq!(primary.right(), place.rect.left + 540.0 - PAD_SIDE);
        assert_eq!(place.buttons[0].left, place.rect.left + PAD_SIDE);
        let mut pixels = vec![0; 1000 * 700];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 1000);
        painter.zone(&canvas, crate::paint::Zone::Pane, kit::Role::Text);
        painter.modal(&mut canvas, 1.0, &dialog);
        let y = f64::from(primary.top) + 10.0;
        let hit = |x: f32| painter.hits().at((f64::from(x), y)).map(|hit| hit.target);
        let button = |index| Some(Target::Modal(ModalSpot::Button(index)));
        assert_eq!(hit(primary.left + 5.0), button(1));
        assert_eq!(hit(place.buttons[0].left + 5.0), button(0));
        // Мимо кнопок, и даже мимо окошка, редактор под затемнением не нажимается.
        let float = Some(Target::Zone(crate::paint::Zone::Float));
        assert_eq!(hit(primary.left - 30.0), float);
        assert_eq!(hit(2.0), float);
        // Внутри окна - заливка поднятой поверхности, основная кнопка залита.
        let inside = pixels[(place.rect.top as usize + 4) * 1000 + place.rect.left as usize + 40];
        assert_eq!(inside, painter.theme.raised);
        let fill = pixels[(primary.top as usize + 2) * 1000 + primary.left as usize + 2];
        assert_eq!(fill, painter.theme.primary);
    }

    #[test]
    fn checks_are_rows_under_the_text_and_close_sits_in_the_head() {
        let mut painter = Painter::new();
        let checks = [
            Check {
                name: "a.php",
                dir: "app",
                on: true,
            },
            Check {
                name: "b.php",
                dir: "",
                on: false,
            },
        ];
        let dialog = Dialog {
            width: 560.0,
            warning: false,
            title: "Сохранить изменения перед выходом?",
            close: true,
            name: "",
            text: "несохранённые правки пропадут",
            checks: &checks,
            note: "Enter не нажимает кнопку: Tab - к кнопке",
            buttons: &[
                ("Не сохранять", Role::Danger),
                ("Отменить", Role::Secondary),
                ("Сохранить и выйти", Role::Primary),
            ],
            focus: Focus::Row(1),
            shift: (0.0, 0.0),
        };
        let place = painter.place(1.0, &dialog, area());
        let mut pixels = vec![0; 1000 * 700];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 1000);
        painter.modal(&mut canvas, 1.0, &dialog);
        let x = f64::from(place.rect.left + 100.0);
        let at = |y: i32| painter.hits().at((x, f64::from(y))).map(|hit| hit.target);
        let row = |index| Some(Target::Modal(ModalSpot::Check(index)));
        let first = place.list + LIST_PAD as i32;
        assert_eq!(at(first + 4), row(0));
        assert_eq!(at(first + ROW as i32 + 4), row(1));
        // Список, подпись и кнопки не налезают друг на друга.
        let list_end = first + 2 * ROW as i32 + LIST_PAD as i32;
        assert!(place.note >= list_end);
        assert!(place.buttons[2].top >= place.note + NOTE as i32);
        let close = place.rect.left + place.rect.width - PAD_SIDE;
        let head = f64::from(place.rect.top) + f64::from(PAD_TOP) + 10.0;
        let hit = painter
            .hits()
            .at((f64::from(close), head))
            .map(|hit| hit.target);
        assert_eq!(hit, Some(Target::Modal(ModalSpot::Close)));
        // Без выбранной основной кнопки клавиши Enter на ней нет.
        assert!(!place.enter);
    }

    #[test]
    fn shifted_dialog_is_drawn_and_hit_where_it_moved_and_stays_inside() {
        let mut painter = Painter::new();
        let mut dialog = Dialog {
            width: 480.0,
            warning: false,
            title: "Убрать в корзину?",
            close: true,
            name: "a.php",
            text: "уберётся в корзину",
            checks: &[],
            note: "",
            buttons: &[("Отменить", Role::Secondary), ("В корзину", Role::Primary)],
            focus: Focus::Button(1),
            shift: (0.0, 0.0),
        };
        let middle = painter.place(1.0, &dialog, area()).rect;
        dialog.shift = (-100.0, 50.0);
        let mut pixels = vec![0; 1000 * 700];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 1000);
        assert_eq!(painter.modal(&mut canvas, 1.0, &dialog), (-100.0, 50.0));
        let place = painter.place(1.0, &dialog, area());
        assert_eq!(place.rect.left, middle.left - 100.0);
        assert_eq!(place.rect.top, middle.top + 50);
        let hit = |x: f32, y: i32| {
            let hit = painter.hits().at((f64::from(x), f64::from(y))).cloned();
            hit.map(|hit| (hit.target, hit.role))
        };
        // Шапку тянут, кнопка закрытия в ней нажимается; кнопки - на сдвинутом месте.
        let head = (place.rect.left + 120.0, place.rect.top + 10);
        let drag = (Target::Modal(ModalSpot::Head), kit::Role::Drag);
        assert_eq!(hit(head.0, head.1), Some(drag));
        let close = place.rect.right() - PAD_SIDE;
        let close_hit = hit(close, place.rect.top + PAD_TOP as i32 + 10);
        assert_eq!(
            close_hit.map(|hit| hit.0),
            Some(Target::Modal(ModalSpot::Close))
        );
        let button = place.buttons[1];
        let pressed = hit(button.left + 5.0, button.top + 5).map(|hit| hit.0);
        assert_eq!(pressed, Some(Target::Modal(ModalSpot::Button(1))));
        // Сдвиг за край упирается: окошко целиком в окне, сдвиг - до края.
        dialog.shift = (5000.0, -5000.0);
        let place = painter.place(1.0, &dialog, area());
        assert_eq!(place.rect.right(), 1000.0);
        assert_eq!(place.rect.top, 0);
        assert_eq!(
            place.shift,
            (1000.0 - 480.0 - middle.left, -middle.top as f32)
        );
    }
}
