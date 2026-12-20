//! Раздел "Клавиши" экрана настроек: закреплённый верх (поле поиска с переключателем поиска по
//! нажатию, сегменты, "Сбросить все"), под чертой - действия группами: имя, плашки сочетаний,
//! кнопки "+" и "↺" у выбранной и наведённой строки; всплывающая поверхность записи у плашки
//! (`keys_popup`).

use super::control::{control_edges, segment_edges};
use super::keys_popup::KeyPopup;
use super::layout::Frame;
use super::{
    BODY_TOP, COLUMN, CONTROL, Control, GROUP_GAP, GROUP_HEAD, PINNED_GAP, Part, ROW, ROW_PAD, Spot,
};
use crate::draw::base::{
    FILL_HOVER, FILL_SELECTED, Face, Painter, Rect,
    kit::{
        Area, Canvas, ChipLook, FieldSpot, FieldState, Frame as FieldFrame, Ghost, Icon, Input,
        KEY_CHIP, KeyChip, Layer, Role, Size, Target, Tip, blend,
    },
    size,
};
use crate::text::{Text, t};

/// Поле поиска и переключатель рядом, их промежуток; промежуток до сегментов; поля значка в поле.
pub(crate) const SEARCH: f32 = 32.0;
pub(crate) const SEARCH_GAP: f32 = 8.0;
pub(crate) const SEGMENTS_GAP: f32 = 12.0;
pub(crate) const SEARCH_PAD: f32 = 10.0;
/// Промежуток между плашками строки и место под две кнопки строки (24 и 4).
pub(crate) const CHIP_GAP: f32 = 6.0;
pub(crate) const BUTTON: f32 = 24.0;
pub(crate) const BUTTONS: f32 = 2.0 * BUTTON + 4.0;
/// Верх надписи пустого списка.
pub(crate) const EMPTY_TOP: f32 = 48.0;

/// Вкладка "Клавиши" для отрисовки.
pub struct KeysView {
    pub search: KeySearch,
    /// Включён поиск по нажатию.
    pub by_press: bool,
    /// Подписи сегментов и номер включённого.
    pub segments: Vec<String>,
    pub segment: usize,
    /// Есть изменённые действия: без них "Сбросить все" отключена.
    pub changed: bool,
    pub lines: Vec<KeyLine>,
    /// Выбранная строка - номер в `lines`.
    pub picked: Option<usize>,
    /// Надпись пустого списка.
    pub empty: String,
    pub popup: Option<KeyPopup>,
}

/// Что в поле поиска.
pub enum KeySearch {
    /// Набранное: текст, курсор (`None` - поле не в фокусе) и выделение, номера символов.
    Text {
        text: String,
        caret: Option<usize>,
        selection: Option<(usize, usize)>,
    },
    /// Поиск по нажатию: нажатое сочетание; `None` - ждёт нажатия.
    Press(Option<String>),
}

/// Строка списка.
pub enum KeyLine {
    /// Группа действий: имя и где действуют её сочетания.
    Group {
        name: String,
        context: String,
    },
    Act(KeyRow),
}

/// Действие в списке.
pub struct KeyRow {
    pub name: String,
    /// Номера символов имени, совпавших с поиском.
    pub letters: Vec<usize>,
    /// Изменено пользователем: имя цветом `accent`, кнопка "↺".
    pub changed: bool,
    /// Ошибка строки файла настроек об этом действии.
    pub problem: Option<String>,
    pub chips: Vec<KeyChipView>,
}

/// Плашка сочетания для отрисовки.
pub struct KeyChipView {
    pub label: String,
    pub look: ChipLook,
    /// Подсказка у перекрытой или занятой.
    pub tip: Option<String>,
}

/// Место во вкладке "Клавиши". Номера - строка списка (`KeysView::lines`) и плашка в ней.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySpot {
    /// Переключатель поиска по нажатию.
    ByPress,
    Segment(usize),
    ResetAll,
    Row(usize),
    /// Значок ошибки файла у строки.
    Problem(usize),
    Chip(usize, usize),
    /// Крестик плашки.
    Remove(usize, usize),
    /// "+" строки.
    Add(usize),
    /// "↺" строки.
    Reset(usize),
    /// Плашка, её крестик и "+" во всплывающей поверхности.
    PopupChip(usize),
    PopupRemove(usize),
    PopupAdd,
    Cancel,
    Confirm,
}

impl KeySpot {
    /// Строка списка, к которой относится место.
    fn line(self) -> Option<usize> {
        match self {
            KeySpot::Row(line)
            | KeySpot::Problem(line)
            | KeySpot::Chip(line, _)
            | KeySpot::Remove(line, _)
            | KeySpot::Add(line)
            | KeySpot::Reset(line) => Some(line),
            _ => None,
        }
    }
}

fn spot(spot: KeySpot) -> Target {
    Target::Form(Spot::Keys(spot))
}

/// Высота закреплённого верха вкладки с полем сверху и `PINNED_GAP` снизу.
pub(crate) fn pinned(scale: f32) -> f32 {
    (BODY_TOP + SEARCH + SEGMENTS_GAP + CONTROL + PINNED_GAP) * scale
}

/// Верх и высота каждой строки списка от верха колонки и высота всей колонки с полем снизу.
pub(crate) fn plan(view: &KeysView, scale: f32) -> (Vec<(f32, f32)>, f32) {
    let mut y = 0.0;
    let places = view.lines.iter().map(|line| {
        let (gap, tall) = match line {
            KeyLine::Group { .. } => (GROUP_GAP, GROUP_HEAD),
            KeyLine::Act(_) => (0.0, ROW),
        };
        y += gap * scale;
        let place = (y, tall * scale);
        y += tall * scale;
        place
    });
    let places: Vec<(f32, f32)> = places.collect();
    let total = match places.is_empty() {
        true => (EMPTY_TOP + ROW) * scale,
        false => y + BODY_TOP * scale,
    };

    (places, total)
}

/// Левый край и ширина колонки вкладки.
pub(crate) fn column(frame: Frame, scale: f32) -> (f32, f32) {
    (frame.left, frame.column.min(COLUMN * scale))
}

/// Высота прокручиваемого списка вкладки `view` и видимая его часть в модалке `area`.
pub fn keys_extent(scale: f32, view: &KeysView, area: Area) -> (f32, f32) {
    let frame = super::layout::frame(area.width, scale);

    (
        plan(view, scale).1,
        area.height as f32 - frame.body - pinned(scale),
    )
}

/// Отрезок списка, видный целиком, когда видна строка `line` с полями 8.
pub fn keys_span(scale: f32, view: &KeysView, line: usize) -> Option<(f32, f32)> {
    let (places, _) = plan(view, scale);
    let (top, tall) = *places.get(line)?;

    Some((top - 8.0 * scale, top + tall + 8.0 * scale))
}

impl Painter {
    /// Рисует вкладку `view` на холсте содержимого модалки, список сдвинут вверх на `scroll`.
    pub(super) fn keys(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        frame: Frame,
        (view, scroll): (&KeysView, f32),
    ) {
        let Area { width, height, .. } = canvas.area;
        let body = frame.body as usize;
        let top = pinned(scale) as usize;
        let mut list = canvas.part(0, body + top, width, height.saturating_sub(body + top));
        let anchor = self.keys_list(&mut list, scale, frame, (view, scroll));
        let mut head = canvas.part(0, body, width, top);
        self.keys_top(&mut head, scale, frame, view);
        let line = (body + top) as i32 - size(1.0, scale) as i32;
        let hair = self.theme.hair;
        canvas.fill(frame.nav, width as f32, line, size(1.0, scale), hair);
        if let (Some(popup), Some((x, y))) = (&view.popup, anchor) {
            let whole = Area {
                left: 0,
                top: 0,
                width,
                height,
            };
            let at = (x, y + (body + top) as f64);
            self.keys_popup(&mut canvas.above(Layer::Popup), scale, popup, at, whole);
        }
    }

    /// Поле поиска с переключателем, сегменты и "Сбросить все".
    fn keys_top(&mut self, canvas: &mut Canvas, scale: f32, frame: Frame, view: &KeysView) {
        let theme = self.theme;
        let (left, wide) = column(frame, scale);
        let top = (BODY_TOP * scale) as i32;
        let tall = size(SEARCH, scale);
        let field = Rect {
            left,
            top,
            width: (wide - (SEARCH + SEARCH_GAP) * scale).max(0.0),
            height: tall,
        };
        let pad = SEARCH_PAD * scale;
        let sign = Size::S16.width(scale);
        let text_left = left + pad + sign + 8.0 * scale;
        let place = FieldSpot {
            rect: field,
            text: (text_left, (field.right() - pad - text_left).max(0.0)),
            face: Face::Body,
            frame: Some(FieldFrame {
                radius: 6.0,
                under: theme.background,
            }),
        };
        let (input, focus) = match &view.search {
            KeySearch::Text {
                text,
                caret,
                selection,
            } => (
                Input {
                    text,
                    caret: *caret,
                    selection: *selection,
                },
                caret.is_some(),
            ),
            KeySearch::Press(_) => (
                Input {
                    text: "",
                    caret: None,
                    selection: None,
                },
                true,
            ),
        };
        let look = FieldState {
            id: 0,
            focus,
            error: false,
        };
        self.input_field(canvas, scale, place, input, look);
        let at = (left + pad, Size::S16.top(top, tall, scale));
        self.icons
            .draw(canvas, scale, Icon::Search, Size::S16, at, theme.dim);
        let empty = match &view.search {
            KeySearch::Text { text, .. } if text.is_empty() => Some(t(Text::FindAct)),
            KeySearch::Press(None) => Some(t(Text::PressStroke)),
            _ => None,
        };
        if let Some(empty) = empty {
            let at = (text_left, Face::Body.centered(top, tall, scale));
            self.write(canvas, scale, Face::Body, empty, at, theme.dim);
        }
        if let KeySearch::Press(Some(label)) = &view.search {
            let chip_top = top + (tall as i32 - size(KEY_CHIP, scale) as i32) / 2;
            let chip = KeyChip {
                label,
                look: ChipLook::Rest,
                at: (text_left - 4.0 * scale, chip_top),
                under: theme.background,
                target: None,
                remove: None,
                tip: None,
            };
            self.key_chip(canvas, scale, chip);
        }
        let toggle = Ghost {
            rect: Rect {
                left: left + wide - SEARCH * scale,
                top,
                width: SEARCH * scale,
                height: tall,
            },
            radius: 6.0,
            surface: theme.background,
            target: spot(KeySpot::ByPress),
            role: Role::Toggle,
            disabled: false,
        };
        self.icon_button(
            canvas,
            scale,
            (Icon::Keyboard, theme.dim),
            toggle,
            view.by_press,
        );
        let tip = Tip::Button {
            name: t(Text::SearchByPress),
            act: None,
        };
        self.tip(spot(KeySpot::ByPress), tip);
        let row = top + tall as i32 + (SEGMENTS_GAP * scale) as i32;
        let segments = Control::Segments(view.segments.clone(), view.segment);
        let (from, to) = control_edges(self, &segments, left, scale);
        let (from, to) = (left, left + (to - from));
        let high = size(CONTROL, scale);
        let hovered =
            (0..view.segments.len()).find(|&index| self.hover == spot(KeySpot::Segment(index)));
        let edges = segment_edges(self, &view.segments, from, scale);
        for (index, (start, end)) in edges.into_iter().enumerate() {
            let place = Rect {
                left: start,
                top: row,
                width: end - start,
                height: high,
            };
            self.hit(canvas, place, spot(KeySpot::Segment(index)), Role::Toggle);
        }
        let state = (false, hovered.is_some(), hovered.map(Part::Pick));
        self.control(canvas, scale, &segments, (from, to, row), state);
        let label = t(Text::ResetAll);
        let wide_reset = self.labeled_width(Face::Body, label, scale);
        let reset = Ghost {
            rect: Rect {
                left: left + wide - wide_reset,
                top: row,
                width: wide_reset,
                height: high,
            },
            radius: 4.0,
            surface: theme.background,
            target: spot(KeySpot::ResetAll),
            role: Role::Button,
            disabled: !view.changed,
        };
        let sign = (Icon::RotateCcw, label, Face::Body);
        self.labeled_button(canvas, scale, sign, reset, theme.muted);
    }

    /// Строки списка со сдвигом `scroll`; возвращает точку под плашкой (или "+"), у которой
    /// всплывающая поверхность, в пикселях холста списка.
    fn keys_list(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        frame: Frame,
        (view, scroll): (&KeysView, f32),
    ) -> Option<(f64, f64)> {
        let theme = self.theme;
        let (left, wide) = column(frame, scale);
        let (places, _) = plan(view, scale);
        if places.is_empty() {
            let top = ((EMPTY_TOP * scale) - scroll) as i32;
            let sides = (left, left + wide);
            self.list_empty(canvas, scale, (sides, top, size(ROW, scale)), &view.empty);
        }
        let hovered = match self.hover {
            Target::Form(Spot::Keys(spot)) => spot.line(),
            _ => None,
        };
        let mut anchor = None;
        for (index, (line, &(top, tall))) in view.lines.iter().zip(&places).enumerate() {
            let y = top - scroll;
            let shown = y + tall >= 0.0 && y <= canvas.area.height as f32;
            match line {
                KeyLine::Group { name, context } if shown => {
                    let y = y as i32;
                    let used = self.write(canvas, scale, Face::Strong, name, (left, y), theme.text);
                    let at = (left + used + 8.0 * scale, y + scale as i32);
                    self.write(canvas, scale, Face::Caption, context, at, theme.dim);
                }
                KeyLine::Group { .. } => {}
                KeyLine::Act(row) => {
                    let popup = view.popup.as_ref().filter(|popup| popup.line == index);
                    let state = (view.picked == Some(index), hovered == Some(index));
                    let place = (index, (left, wide), y);
                    let at = self.key_row(canvas, scale, place, (row, state, shown), popup);
                    anchor = anchor.or(at);
                }
            }
        }

        anchor
    }

    /// Строка действия `row` номер `index` с верхом `y`; `shown` - видна ли она; возвращает
    /// точку под плашкой всплывающей поверхности `popup`.
    fn key_row(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (index, (left, wide), y): (usize, (f32, f32), f32),
        (row, (picked, lit), shown): (&KeyRow, (bool, bool), bool),
        popup: Option<&KeyPopup>,
    ) -> Option<(f64, f64)> {
        let theme = self.theme;
        let top = y as i32;
        let tall = size(ROW, scale);
        let right = left + wide - ROW_PAD * scale;
        let buttons = right - BUTTONS * scale;
        let looks: Vec<(&str, ChipLook)> = (row.chips.iter())
            .map(|chip| (chip.label.as_str(), chip.look))
            .collect();
        let widths: Vec<f32> = (looks.iter())
            .map(|&look| self.key_chip_width(look, true, scale))
            .collect();
        let gap = CHIP_GAP * scale;
        let chips: f32 = widths.iter().map(|width| width + gap).sum();
        let chip_top = top + (tall as i32 - size(KEY_CHIP, scale) as i32) / 2;
        let below = |x: f32| {
            (
                f64::from(x),
                f64::from(chip_top) + f64::from(KEY_CHIP * scale),
            )
        };
        let mut x = buttons - chips;
        let anchor = match popup.and_then(|popup| popup.chip) {
            Some(chip) => {
                let before: f32 = widths.iter().take(chip).map(|width| width + gap).sum();
                Some(below(x + before))
            }
            None => popup.map(|_| below(buttons)),
        };
        if !shown {
            return anchor;
        }
        let fill = match (picked, lit) {
            (true, _) => Some(blend(theme.background, theme.text, FILL_SELECTED)),
            (false, true) => Some(blend(theme.background, theme.text, FILL_HOVER)),
            _ => None,
        };
        if let Some(fill) = fill {
            canvas.round((left, left + wide), top, tall, 4.0 * scale, fill);
        }
        let under = fill.unwrap_or(theme.background);
        let place = Rect {
            left,
            top,
            width: wide,
            height: tall,
        };
        self.hit(canvas, place, spot(KeySpot::Row(index)), Role::Item);
        let name_left = left + ROW_PAD * scale;
        let room = (x - name_left - 8.0 * scale).max(0.0);
        let name = self.fit(Face::Body, &row.name, room, scale).into_owned();
        let color = if row.changed {
            theme.accent
        } else {
            theme.text
        };
        let text_top = Face::Body.centered(top, tall, scale);
        let used = self.write(
            canvas,
            scale,
            Face::Body,
            &name,
            (name_left, text_top),
            color,
        );
        self.underline(
            canvas,
            scale,
            Face::Body,
            (&name, &row.letters),
            (name_left, text_top),
        );
        if let Some(problem) = &row.problem {
            let sign = Rect {
                left: name_left + used + 6.0 * scale,
                top: Size::S16.top(top, tall, scale),
                width: Size::S16.width(scale),
                height: size(16.0, scale),
            };
            let tip = Tip::Problem {
                text: problem.as_str().into(),
                error: false,
            };
            self.hit_tip(
                canvas,
                sign,
                spot(KeySpot::Problem(index)),
                Role::Glance,
                tip,
            );
            let at = (sign.left, sign.top);
            self.icons
                .draw(canvas, scale, Icon::Warning, Size::S16, at, theme.warning);
        }
        for (at, (chip, width)) in row.chips.iter().zip(&widths).enumerate() {
            let chip = KeyChip {
                label: &chip.label,
                look: chip.look,
                at: (x, chip_top),
                under,
                target: Some(spot(KeySpot::Chip(index, at))),
                remove: Some(spot(KeySpot::Remove(index, at))),
                tip: chip.tip.as_deref(),
            };
            self.key_chip(canvas, scale, chip);
            x += width + gap;
        }
        if picked || lit {
            let mut button = |painter: &mut Painter, at: f32, (sign, name, target)| {
                let ghost = Ghost {
                    rect: Rect {
                        left: at,
                        top: chip_top,
                        width: BUTTON * scale,
                        height: size(BUTTON, scale),
                    },
                    radius: 4.0,
                    surface: under,
                    target,
                    role: Role::Button,
                    disabled: false,
                };
                painter.icon_button(canvas, scale, (sign, theme.dim), ghost, false);
                painter.tip(target, Tip::Button { name, act: None });
            };
            let add = (Icon::Plus, t(Text::AddStroke), spot(KeySpot::Add(index)));
            button(self, buttons, add);
            if row.changed {
                let reset = (
                    Icon::RotateCcw,
                    t(Text::ResetStroke),
                    spot(KeySpot::Reset(index)),
                );
                button(self, buttons + (BUTTON + 4.0) * scale, reset);
            }
        }

        anchor
    }
}
