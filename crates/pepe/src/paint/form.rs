//! Настройки модалкой посреди окна по доскам "Настройки": затемнение, поднятое окно не больше
//! 1100x760 с полями до края окна; слева разделы и файл настроек, справа шапка раздела и
//! группы по ширине модалки: карточки тем и стилей, короткие переключатели
//! сеткой в 1-4 колонки, строки 32 в рамке колонкой не шире 760 с полями, кнопками и сегментами.
//! Подписи - Onest по измеренной ширине.

use super::{
    Area, Canvas, Face, FieldSpot, Input, Layer, Painter, Rect, Target, Zone, blend,
    button::Ghost,
    field::{Frame as FieldFrame, Look},
    float::Lift,
    hits::Role,
    size,
};
use super::{Icon, Size};

/// Чем управляет строка экрана.
pub enum Control {
    /// Заголовок группы: подпись и пояснение рядом.
    Group,
    /// Пояснение под группой мелким текстом.
    Note,
    /// Переключатель.
    Toggle(bool),
    /// Переключатель коротким пунктом: подряд идущие встают сеткой.
    Tile(bool),
    /// Поле со значением: щелчок или Enter - изменить.
    Value(String),
    /// Кнопка с надписью.
    Button(String),
    /// Значение с кнопками "−" и "+" и отключены ли они: значение на пределе.
    Stepper(String, [bool; 2]),
    /// Сегменты и номер включённого.
    Segments(Vec<String>, usize),
    /// Карточки тем или стилей и номер выбранной.
    Cards(Vec<Card>, usize),
}

/// Карточка темы или стиля подсветки.
#[derive(Clone)]
pub struct Card {
    pub name: String,
    /// Пояснение справа от имени ("тёмная", "Helix").
    pub note: String,
    pub background: u32,
    /// Цвет рамы темы: у карточки темы - её панель.
    pub chrome: u32,
    pub text: u32,
    /// Строки образца: куски со своими цветами. У карточки стиля - код, у карточки темы -
    /// полосы длиной в кусок.
    pub sample: Vec<Vec<(&'static str, u32)>>,
    /// Карточка стиля (образец - код), а не темы.
    pub code: bool,
}

/// Строка экрана настроек.
pub struct Field<A = ()> {
    pub label: String,
    /// Пояснение под подписью (у группы - рядом).
    pub caption: String,
    pub control: Control,
    /// Что делает строка: его разбирает экран настроек, отрисовке оно не нужно.
    pub act: A,
}

/// Что на экране настроек стоит под точкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Section(usize),
    /// Строка раздела и часть в ней: карточка, сегмент, "−" (0) или "+" (1) у значения.
    Row(usize, Option<usize>),
    /// Кнопка закрытия в шапке.
    Close,
    /// Путь файла настроек внизу разделов.
    File,
    /// Затемнение вокруг модалки.
    Outside,
    /// Шапка: за неё модалку тянут.
    Head,
}

/// Экран настроек для отрисовки: разделы и выбранный, строки и выбранная, сдвиг колонки,
/// путь файла настроек.
pub struct Form<'a, A> {
    pub sections: &'a [&'a str],
    pub section: usize,
    pub rows: &'a [Field<A>],
    pub picked: usize,
    /// Сдвиг колонки вверх, в пикселях.
    pub scroll: f32,
    pub file: &'a str,
    /// Правка значения выбранной строки: текст, курсор и выделение её поля.
    pub editing: Option<Input<'a>>,
    /// Сдвиг модалки от места посреди окна, в пикселях.
    pub shift: (f32, f32),
}

/// Размеры по доскам при масштабе 1: разделы 272 (строка 24, поля 12 и 8), подвал разделов
/// 68, шапка 36, поля содержимого 24/32, колонка строк не шире 760, строка 32 с полями 12,
/// пункт сетки 28 шириной 240-340 через 12 и 2, не больше 4 в ряду, промежуток групп 24,
/// карточки тем 134x158 и стилей 181x148 через 12.
const NAV: f32 = 272.0;
/// Модалка не больше 1100x760, поля до края окна 24.
const MODAL: (f32, f32) = (1100.0, 760.0);
const MODAL_MARGIN: f32 = 24.0;
const NAV_PAD: f32 = 12.0;
const NAV_ROW: f32 = 24.0;
const NAV_TOP: f32 = 46.0;
const FOOT: f32 = 68.0;
const HEAD: f32 = 36.0;
const BODY_TOP: f32 = 24.0;
const BODY_SIDE: f32 = 32.0;
const COLUMN: f32 = 760.0;
pub const ROW: f32 = 32.0;
const ROW_PAD: f32 = 12.0;
const TILE: f32 = 28.0;
const TILE_WIDTH: (f32, f32) = (240.0, 340.0);
const TILE_GAP: (f32, f32) = (12.0, 2.0);
const TILES: usize = 4;
const GROUP_GAP: f32 = 24.0;
const GROUP_HEAD: f32 = 26.0;
const NOTE: f32 = 20.0;
const THEME_CARD: (f32, f32) = (134.0, 158.0);
const STYLE_CARD: (f32, f32) = (181.0, 148.0);
const CARD_GAP: f32 = 12.0;
/// Высота контрола в строке (`control-sm`), переключатель 28x16, поле не уже 120, значение с кнопками 100.
const CONTROL: f32 = 24.0;
const SWITCH: (f32, f32) = (28.0, 16.0);
const VALUE_MIN: f32 = 120.0;
const STEPPER: f32 = 100.0;
const CONTROL_PAD: f32 = 12.0;
/// Волосяная черта (`line-hair`): доля текста поверх фона.
const HAIR: u32 = 0x17;

/// Место части экрана: где строка раздела и что в ней.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    /// Сдвиг от левого края содержимого.
    left: f32,
    width: f32,
    top: f32,
    height: f32,
    /// Строка в рамке: первая и последняя в своей рамке.
    framed: Option<(bool, bool)>,
}

/// Части экрана в области шириной `width`.
#[derive(Clone, Copy)]
struct Frame {
    nav: f32,
    /// Левый край и ширина содержимого, верх содержимого (под шапкой).
    left: f32,
    column: f32,
    body: f32,
}

/// Место модалки настроек в окне размером `width` на `height`: посередине.
pub fn form_area((width, height): (usize, usize), scale: f32) -> Area {
    let margin = 2.0 * MODAL_MARGIN * scale;
    let fit = |most: f32, room: usize| (most * scale).min(room as f32 - margin).max(0.0) as usize;
    let (inner_width, inner_height) = (fit(MODAL.0, width), fit(MODAL.1, height));

    Area {
        left: (width - inner_width) / 2,
        top: (height - inner_height) / 2,
        width: inner_width,
        height: inner_height,
    }
}

fn frame(width: usize, scale: f32) -> Frame {
    let nav = (NAV * scale).min(width as f32 * 0.35);
    let side = BODY_SIDE * scale;
    let column = (width as f32 - nav - 2.0 * side).max(0.0);

    Frame {
        nav,
        left: nav + side,
        column,
        body: HEAD * scale,
    }
}

fn framed(control: &Control) -> bool {
    !matches!(
        control,
        Control::Group | Control::Note | Control::Cards(..) | Control::Tile(_)
    )
}

/// Колонок сетки пунктов и ширина пункта в содержимом шириной `column`.
fn tiles(column: f32, scale: f32) -> (usize, f32) {
    let (least, most) = (TILE_WIDTH.0 * scale, TILE_WIDTH.1 * scale);
    let gap = TILE_GAP.0 * scale;
    let per = (((column + gap) / (least + gap)).floor() as usize).clamp(1, TILES);
    let width = ((column - (per - 1) as f32 * gap) / per as f32).clamp(0.0, most);

    (per, width)
}

/// Карточек в ряду и размер карточки для колонки шириной `column`.
fn grid(cards: &[Card], column: f32, scale: f32) -> (usize, (f32, f32)) {
    let (width, height) = match cards.first().is_some_and(|card| card.code) {
        true => STYLE_CARD,
        false => THEME_CARD,
    };
    let (width, height, gap) = (width * scale, height * scale, CARD_GAP * scale);
    let per = (((column + gap) / (width + gap)).floor() as usize).max(1);

    (per, (width, height))
}

/// Места строк `rows` в содержимом шириной `column` от его верха и высота всего содержимого.
fn plan<A>(rows: &[Field<A>], column: f32, scale: f32) -> (Vec<Placed>, f32) {
    let mut top = BODY_TOP * scale;
    let mut placed = Vec::with_capacity(rows.len());
    let (per, tile) = tiles(column, scale);
    // Первый пункт идущей сетки и её верх.
    let mut run = (0, 0.0);
    for (index, row) in rows.iter().enumerate() {
        if let Control::Tile(_) = row.control {
            let after_tile = index > 0 && matches!(rows[index - 1].control, Control::Tile(_));
            if !after_tile {
                run = (index, top);
            }
            let at = index - run.0;
            let line = (at / per) as f32;
            let place = Placed {
                left: (at % per) as f32 * (tile + TILE_GAP.0 * scale),
                width: tile,
                top: run.1 + line * (TILE + TILE_GAP.1) * scale,
                height: TILE * scale,
                framed: None,
            };
            top = place.top + place.height;
            placed.push(place);
            continue;
        }
        let framed_here = framed(&row.control);
        let before = index.checked_sub(1).map(|at| framed(&rows[at].control));
        let after = rows.get(index + 1).map(|next| framed(&next.control));
        if matches!(row.control, Control::Group) && index > 0 {
            top += GROUP_GAP * scale;
        }
        let height = match &row.control {
            Control::Group => GROUP_HEAD * scale,
            Control::Note => NOTE * scale,
            Control::Cards(cards, _) => {
                let (per, (_, tall)) = grid(cards, column, scale);
                let lines = cards.len().div_ceil(per).max(1);
                lines as f32 * tall + (lines - 1) as f32 * CARD_GAP * scale
            }
            _ => ROW * scale,
        };
        // Пояснение под рамкой или сеткой отходит от неё.
        let under = index > 0 && matches!(rows[index - 1].control, Control::Tile(_));
        if matches!(row.control, Control::Note) && (before == Some(true) || under) {
            top += 8.0 * scale;
        }
        let width = match framed_here {
            true => column.min(COLUMN * scale),
            false => column,
        };
        placed.push(Placed {
            left: 0.0,
            width,
            top,
            height,
            framed: framed_here.then_some((before != Some(true), after != Some(true))),
        });
        top += height;
    }

    (placed, top + BODY_TOP * scale)
}

/// Края контрола строки `row` в колонке с правым краем `right` (поля строки уже вычтены).
fn control_edges(painter: &mut Painter, control: &Control, right: f32, scale: f32) -> (f32, f32) {
    let pad = CONTROL_PAD * scale;
    let width = match control {
        Control::Toggle(_) | Control::Tile(_) => SWITCH.0 * scale,
        Control::Value(value) => {
            (painter.measure(Face::Body, value, scale) + 2.0 * pad).max(VALUE_MIN * scale)
        }
        Control::Button(label) => painter.measure(Face::Strong, label, scale) + 2.0 * pad,
        Control::Stepper(..) => STEPPER * scale,
        Control::Segments(items, _) => {
            let items: f32 = (items.iter())
                .map(|item| painter.measure(Face::Body, item, scale) + 2.0 * pad)
                .sum();
            items + 4.0 * scale
        }
        _ => 0.0,
    };

    (right - width, right)
}

/// Края сегментов от левого края `left`.
fn segment_edges(
    painter: &mut Painter,
    items: &[String],
    left: f32,
    scale: f32,
) -> Vec<(f32, f32)> {
    let pad = CONTROL_PAD * scale;
    let mut x = left + 2.0 * scale;
    (items.iter())
        .map(|item| {
            let width = painter.measure(Face::Body, item, scale) + 2.0 * pad;
            x += width;
            (x - width, x)
        })
        .collect()
}

/// Рисует скруглённый прямоугольник с кольцом толщиной `ring` цветом `edge` и заливкой `fill`.
fn ringed(
    canvas: &mut Canvas,
    (left, right): (f32, f32),
    (top, height): (i32, usize),
    (radius, ring): (f32, f32),
    (edge, fill): (u32, u32),
) {
    canvas.round((left, right), top, height, radius, edge);
    let inner = (left + ring, right - ring);
    let rest = height.saturating_sub(2 * ring as usize);
    canvas.round(
        inner,
        top + ring as i32,
        rest,
        (radius - ring).max(0.0),
        fill,
    );
}

/// Поле значения между краями `from` и `to` с верхом `top`.
fn value_spot((from, to, top): (f32, f32, i32), scale: f32, under: u32) -> FieldSpot {
    let pad = CONTROL_PAD * scale;

    FieldSpot {
        rect: Rect {
            left: from,
            top,
            width: to - from,
            height: size(CONTROL, scale),
        },
        text: (from + pad, (to - from - 2.0 * pad).max(0.0)),
        face: Face::Body,
        frame: Some(FieldFrame { radius: 6.0, under }),
    }
}

impl Painter {
    /// Высота колонки раздела и видимая её часть: по ним ограничивается сдвиг.
    pub fn form_extent<A>(&mut self, scale: f32, rows: &[Field<A>], area: Area) -> (f32, f32) {
        let frame = frame(area.width, scale);

        (
            plan(rows, frame.column, scale).1,
            area.height as f32 - frame.body,
        )
    }

    /// Отрезок колонки, видный целиком, когда видна строка `picked` с полями 8.
    pub fn form_span<A>(
        &mut self,
        scale: f32,
        (rows, picked): (&[Field<A>], usize),
        area: Area,
    ) -> Option<(f32, f32)> {
        let frame = frame(area.width, scale);
        let (placed, _) = plan(rows, frame.column, scale);
        let row = placed.get(picked)?;

        Some((row.top - 8.0 * scale, row.top + row.height + 8.0 * scale))
    }

    /// Рисует модалку настроек `form` посреди окна `whole` (со сдвигом) над затемнением: под ней
    /// ничего не наводится, щелчок по затемнению - `Spot::Outside`. Возвращает сдвиг после упора
    /// в края окна.
    pub fn form_modal<A>(&mut self, whole: &mut Canvas, scale: f32, form: &Form<A>) -> (f32, f32) {
        let window = (whole.area.width, whole.area.height);
        let area = form_area(window, scale);
        let middle = Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        let (moved, shift) = super::modal::moved(middle, form.shift, window);
        let area = Area {
            left: moved.left as usize,
            top: moved.top as usize,
            ..area
        };
        let canvas = &mut whole.above(Layer::Modal);
        self.zone(canvas, Zone::Pane, Role::Area);
        let all = Rect {
            left: 0.0,
            top: 0,
            width: canvas.area.width as f32,
            height: canvas.area.height,
        };
        self.hit(canvas, all, Target::Form(Spot::Outside), Role::Area);
        let rect = Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        self.hit(canvas, rect, Target::Zone(Zone::Pane), Role::Area);
        self.scrim(canvas, scale, Some((rect, Lift::High)));
        self.shadow(canvas, scale, rect, Lift::High);
        let ring = size(1.0, scale);
        let wide = (rect.left - ring as f32, rect.right() + ring as f32);
        let radius = Lift::High.radius() * scale + ring as f32;
        let (top, tall) = (rect.top - ring as i32, rect.height + 2 * ring);
        canvas.round(wide, top, tall, radius, self.theme.strong);
        let mut inside = canvas.part(area.left, area.top, area.width, area.height);
        self.form(&mut inside, scale, form);

        shift
    }

    /// Рисует содержимое модалки настроек на весь холст со скруглёнными углами.
    fn form<A>(&mut self, canvas: &mut Canvas, scale: f32, form: &Form<A>) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let frame = frame(width, scale);
        let hover = match self.hover {
            Target::Form(spot) => Some(spot),
            _ => None,
        };
        // Разделы на раме, содержимое на фоне; углы модалки скруглены.
        let radius = Lift::High.radius() * scale;
        canvas.round((0.0, width as f32), 0, height, radius, theme.chrome);
        let seam = (frame.nav - radius).max(0.0);
        canvas.round((seam, width as f32), 0, height, radius, theme.background);
        canvas.fill(seam, frame.nav, 0, height, theme.chrome);
        let pad = NAV_PAD * scale;
        let title_top = Face::Title.centered((8.0 * scale) as i32, size(20.0, scale), scale);
        self.write(
            canvas,
            scale,
            Face::Title,
            "Настройки",
            (pad + 6.0 * scale, title_top),
            theme.text,
        );
        let row = size(NAV_ROW, scale);
        for (index, name) in form.sections.iter().enumerate() {
            let y = (NAV_TOP * scale) as i32 + (index * row) as i32;
            let place = (pad - 6.0 * scale, frame.nav - pad + 6.0 * scale);
            let line = Rect {
                left: 0.0,
                top: y,
                width: frame.nav,
                height: row,
            };
            let target = Target::Form(Spot::Section(index));
            self.hit(canvas, line, target, Role::Item);
            let chosen = index == form.section;
            let fill = match () {
                _ if chosen => Some(super::on_frame(&theme, super::FILL_SELECTED)),
                _ if hover == Some(Spot::Section(index)) => {
                    Some(super::on_frame(&theme, super::FILL_HOVER))
                }
                _ => None,
            };
            if let Some(fill) = fill {
                canvas.round(place, y, row, 4.0 * scale, fill);
            }
            let (face, color) = match chosen {
                true => (Face::Strong, theme.text),
                false => (Face::Body, theme.muted),
            };
            let top = face.centered(y, row, scale);
            self.write(canvas, scale, face, name, (pad + 2.0 * scale, top), color);
        }
        let foot = height as f32 - FOOT * scale;
        let file_spot = Rect {
            left: 0.0,
            top: foot as i32,
            width: frame.nav,
            height: height.saturating_sub(foot as usize),
        };
        let target = Target::Form(Spot::File);
        self.hit(canvas, file_spot, target, Role::Button);
        canvas.fill(0.0, frame.nav, foot as i32, size(1.0, scale), theme.hair);
        let caption_top = foot as i32 + (12.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Caption,
            "Хранятся в файле",
            (pad + 4.0 * scale, caption_top),
            theme.dim,
        );
        let room = frame.nav - 2.0 * pad - 28.0 * scale;
        let file = self.fit(Face::Mono, form.file, room, scale).into_owned();
        let path_top = caption_top + size(22.0, scale) as i32;
        let lit = hover == Some(Spot::File);
        let path_color = if lit { theme.text } else { theme.muted };
        let path_width = self.write(
            canvas,
            scale,
            Face::Mono,
            &file,
            (pad + 4.0 * scale, path_top),
            path_color,
        );
        let sign_top = Size::S16.top(path_top, Face::Mono.line(scale), scale);
        let sign_left = pad + 4.0 * scale + path_width + 8.0 * scale;
        self.icons.draw(
            canvas,
            scale,
            Icon::External,
            Size::S16,
            (sign_left, sign_top),
            path_color,
        );
        canvas.fill(frame.nav, frame.nav + scale.max(1.0), 0, height, theme.hair);

        // Колонка раздела под шапкой: сдвинута на `scroll`.
        let (placed, _) = plan(form.rows, frame.column, scale);
        let body = frame.body as usize;
        let mut column = canvas.part(0, body, width, height.saturating_sub(body));
        let shift = form.scroll;
        let mut boxed: Option<f32> = None;
        for place in &placed {
            let top = place.top - shift;
            if let Some((first, last)) = place.framed {
                if first {
                    boxed = Some(top);
                }
                if last && let Some(from) = boxed.take() {
                    let edges = (frame.left, frame.left + place.width);
                    let tall = (top + place.height - from).round() as usize;
                    let hair = blend(theme.background, theme.text, 0x26);
                    ringed(
                        &mut column,
                        edges,
                        (from.round() as i32, tall),
                        (10.0 * scale, scale.max(1.0)),
                        (hair, theme.background),
                    );
                }
            }
        }
        for (index, (row, place)) in form.rows.iter().zip(&placed).enumerate() {
            let top = place.top - shift;
            if top + place.height < 0.0 || top > column.area.height as f32 {
                continue;
            }
            let picked = index == form.picked;
            let part = match hover {
                Some(Spot::Row(at, part)) if at == index => Some(part),
                _ if self.hover == Target::Field(index) => Some(None),
                _ => None,
            };
            let editing = form.editing.filter(|_| picked);
            self.form_row(
                &mut column,
                scale,
                frame,
                (index, row, top, place),
                (picked, part, editing),
            );
        }
        // Шапка над колонкой: имя раздела, кнопка закрытия.
        canvas.fill(
            frame.nav,
            width as f32,
            body as i32 - size(1.0, scale) as i32,
            size(1.0, scale),
            theme.hair,
        );
        let name = form.sections.get(form.section).copied().unwrap_or_default();
        let head_top = Face::Title.centered(0, body, scale);
        let x = frame.nav + 16.0 * scale;
        let wide = self.write(canvas, scale, Face::Title, name, (x, head_top), theme.text);
        let note_top = Face::Caption.centered(0, body, scale);
        self.write(
            canvas,
            scale,
            Face::Caption,
            "применяется сразу",
            (x + wide + 8.0 * scale, note_top),
            theme.dim,
        );
        let grip = super::Rect {
            left: 0.0,
            top: 0,
            width: width as f32,
            height: body,
        };
        self.hit(canvas, grip, Target::Form(Spot::Head), Role::Drag);
        let side = 24.0 * scale;
        let close = super::Rect {
            left: width as f32 - 8.0 * scale - side,
            top: (body as i32 - side as i32) / 2,
            width: side,
            height: side as usize,
        };
        let ghost = Ghost {
            rect: close,
            radius: 6.0,
            surface: theme.background,
            target: Target::Form(Spot::Close),
            role: Role::Button,
            disabled: false,
        };
        self.icon_button(canvas, scale, Icon::X, ghost, false);
    }

    /// Строка раздела с верхом `top`: `picked` - выбрана клавишами, `part` - часть под
    /// указателем (`Some(None)` - вся строка).
    fn form_row<A>(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        frame: Frame,
        (index, row, top, place): (usize, &Field<A>, f32, &Placed),
        (picked, part, editing): (bool, Option<Option<usize>>, Option<Input>),
    ) {
        let theme = self.theme;
        let lit = part.is_some();
        let spot = |part| Target::Form(Spot::Row(index, part));
        match &row.control {
            Control::Group => {
                let y = top as i32;
                let x = frame.left;
                let wide = self.write(canvas, scale, Face::Strong, &row.label, (x, y), theme.text);
                if !row.caption.is_empty() {
                    let at = (x + wide + 8.0 * scale, y + scale as i32);
                    self.write(canvas, scale, Face::Caption, &row.caption, at, theme.dim);
                }
            }
            Control::Note => {
                let at = (
                    frame.left,
                    Face::Caption.centered(top as i32, place.height as usize, scale),
                );
                self.write(canvas, scale, Face::Caption, &row.label, at, theme.dim);
            }
            Control::Cards(cards, selected) => {
                let (per, (width, height)) = grid(cards, frame.column, scale);
                let gap = CARD_GAP * scale;
                for (at, card) in cards.iter().enumerate() {
                    let x = frame.left + (at % per) as f32 * (width + gap);
                    let y = top + (at / per) as f32 * (height + gap);
                    let place = Rect {
                        left: x,
                        top: y as i32,
                        width,
                        height: height as usize,
                    };
                    self.hit(canvas, place, spot(Some(at)), Role::Toggle);
                    let hovered = part == Some(Some(at));
                    let focus = picked && at == *selected;
                    self.card(
                        canvas,
                        scale,
                        card,
                        (x, y, width, height),
                        (at == *selected, hovered, focus),
                    );
                }
            }
            control => {
                let y = top as i32;
                let tall = place.height as usize;
                let hair = size(1.0, scale);
                let (x, wide) = (frame.left + place.left, place.width);
                let left = x + ROW_PAD * scale;
                let right = x + wide - ROW_PAD * scale;
                if place.framed.is_some_and(|(first, _)| !first) {
                    let line = blend(theme.background, theme.text, HAIR);
                    canvas.fill(left, right, y, hair, line);
                }
                // Пункт сетки без рамки: под указателем - подложка.
                if place.framed.is_none() && lit {
                    let fill = blend(theme.background, theme.text, super::FILL_HOVER);
                    canvas.round((x, x + wide), y, tall, 6.0 * scale, fill);
                }
                let (from, to) = control_edges(self, control, right, scale);
                let control_top = y + (tall as i32 - size(CONTROL, scale) as i32) / 2;
                let high = size(CONTROL, scale);
                // У значения с кнопками и сегментов нажимается только сам контрол.
                match control {
                    Control::Stepper(_, off) => {
                        let half = (to - from) / 2.0;
                        for (part, &off) in off.iter().enumerate() {
                            let place = Rect {
                                left: from + part as f32 * half,
                                top: control_top,
                                width: half,
                                height: high,
                            };
                            self.hit_off(canvas, place, spot(Some(part)), Role::Button, off);
                        }
                    }
                    Control::Segments(items, _) => {
                        let edges = segment_edges(self, items, from, scale);
                        for (part, (left, right)) in edges.into_iter().enumerate() {
                            let place = Rect {
                                left,
                                top: control_top,
                                width: right - left,
                                height: high,
                            };
                            self.hit(canvas, place, spot(Some(part)), Role::Toggle);
                        }
                    }
                    _ => {
                        let place = Rect {
                            left: x,
                            top: y,
                            width: wide,
                            height: tall,
                        };
                        let role = match control {
                            Control::Toggle(_) | Control::Tile(_) => Role::Toggle,
                            _ => Role::Button,
                        };
                        self.hit(canvas, place, spot(None), role);
                    }
                }
                // Подпись и мелко за ней пояснение или состояние - в одну строку.
                let room = (from - left - 16.0 * scale).max(0.0);
                let label = self.fit(Face::Body, &row.label, room, scale).into_owned();
                let at = (left, Face::Body.centered(y, tall, scale));
                let used = self.write(canvas, scale, Face::Body, &label, at, theme.text);
                let rest = room - used - 8.0 * scale;
                if !row.caption.is_empty() && rest > 0.0 {
                    let caption = self
                        .fit(Face::Caption, &row.caption, rest, scale)
                        .into_owned();
                    let at = (
                        left + used + 8.0 * scale,
                        Face::Caption.centered(y, tall, scale),
                    );
                    self.write(canvas, scale, Face::Caption, &caption, at, theme.dim);
                }
                if let Control::Value(value) = control {
                    let spot = value_spot((from, to, control_top), scale, theme.background);
                    let input = editing.unwrap_or(Input {
                        text: value,
                        caret: None,
                        selection: None,
                    });
                    let look = Look {
                        id: index,
                        focus: picked,
                        error: false,
                    };
                    return self.input_field(canvas, scale, spot, input, look);
                }
                self.control(
                    canvas,
                    scale,
                    control,
                    (from, to, control_top),
                    (picked, lit, part.flatten()),
                );
            }
        }
    }

    /// Контрол строки между краями `from` и `to` с верхом `top`.
    fn control(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        control: &Control,
        (from, to, top): (f32, f32, i32),
        (picked, lit, part): (bool, bool, Option<usize>),
    ) {
        let theme = self.theme;
        let tall = size(CONTROL, scale);
        let ring = scale.max(1.0);
        let pad = CONTROL_PAD * scale;
        let radius = 6.0 * scale;
        // Выбранный клавишами контрол - в кольце фокуса (`snout`).
        if picked && !matches!(control, Control::Toggle(_) | Control::Tile(_)) {
            let glow = blend(theme.background, theme.accent, 0x29);
            canvas.round(
                (from - 3.0 * scale, to + 3.0 * scale),
                top - (3.0 * scale) as i32,
                tall + size(6.0, scale),
                radius + 3.0 * scale,
                glow,
            );
        }
        let edge = if picked { theme.accent } else { theme.control };
        match control {
            Control::Toggle(on) | Control::Tile(on) => {
                let (wide, high) = (SWITCH.0 * scale, size(SWITCH.1, scale));
                let y = top + (tall as i32 - high as i32) / 2;
                if picked {
                    let glow = blend(theme.background, theme.accent, 0x29);
                    canvas.round(
                        (from - 3.0 * scale, from + wide + 3.0 * scale),
                        y - (3.0 * scale) as i32,
                        high + size(6.0, scale),
                        high as f32,
                        glow,
                    );
                }
                let (track, knob) = match on {
                    true => (theme.accent, theme.background),
                    false => (theme.inset, if lit { theme.text } else { theme.muted }),
                };
                let border = if *on {
                    theme.accent
                } else if lit {
                    theme.dim
                } else {
                    theme.control
                };
                ringed(
                    canvas,
                    (from, from + wide),
                    (y, high),
                    (high as f32 / 2.0, ring),
                    (border, track),
                );
                let dot = high as f32 - 6.0 * scale;
                let x = match on {
                    true => from + wide - 3.0 * scale - dot,
                    false => from + 3.0 * scale,
                };
                canvas.round(
                    (x, x + dot),
                    y + (3.0 * scale) as i32,
                    dot as usize,
                    dot / 2.0,
                    knob,
                );
            }
            Control::Button(label) => {
                let fill = if lit {
                    self.raised_hover()
                } else {
                    theme.raised
                };
                ringed(
                    canvas,
                    (from, to),
                    (top, tall),
                    (radius, ring),
                    (edge, fill),
                );
                let text_top = Face::Strong.centered(top, tall, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Strong,
                    label,
                    (from + pad, text_top),
                    theme.text,
                );
            }
            Control::Stepper(value, off) => {
                ringed(
                    canvas,
                    (from, to),
                    (top, tall),
                    (radius, ring),
                    (edge, theme.inset),
                );
                let middle = (from + to) / 2.0;
                let half = (to - from) / 2.0;
                for (index, sign) in [Icon::Minus, Icon::Plus].into_iter().enumerate() {
                    let x = from + index as f32 * half;
                    let hovered = lit && part == Some(index);
                    if hovered {
                        let fill = blend(theme.inset, theme.text, super::FILL_HOVER);
                        canvas.round(
                            (x + 2.0 * scale, x + half - 2.0 * scale),
                            top + 2 * ring as i32,
                            tall - 4 * ring as usize,
                            4.0 * scale,
                            fill,
                        );
                    }
                    let side = if index == 0 {
                        x + 6.0 * scale
                    } else {
                        to - 6.0 * scale - Size::S16.width(scale)
                    };
                    let color = match () {
                        _ if off[index] => theme.disabled,
                        _ if hovered => theme.text,
                        _ => theme.dim,
                    };
                    self.icons.draw(
                        canvas,
                        scale,
                        sign,
                        Size::S16,
                        (side, Size::S16.top(top, tall, scale)),
                        color,
                    );
                }
                let wide = self.measure(Face::Mono, value, scale);
                let text_top = Face::Mono.centered(top, tall, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Mono,
                    value,
                    (middle - wide / 2.0, text_top),
                    theme.text,
                );
            }
            Control::Segments(items, on) => {
                let hair = blend(theme.background, theme.text, HAIR);
                ringed(
                    canvas,
                    (from, to),
                    (top, tall),
                    (radius, ring),
                    (hair, theme.inset),
                );
                let edges = segment_edges(self, items, from, scale);
                let inner = tall - size(4.0, scale);
                for (index, (item, (left, right))) in items.iter().zip(edges).enumerate() {
                    let y = top + (2.0 * scale) as i32;
                    let hovered = lit && part == Some(index);
                    let color = match () {
                        _ if index == *on => {
                            let strong = blend(theme.raised, theme.text, 0x26);
                            ringed(
                                canvas,
                                (left, right),
                                (y, inner),
                                (4.0 * scale, ring),
                                (strong, theme.raised),
                            );
                            theme.text
                        }
                        _ if hovered => {
                            let fill = blend(theme.inset, theme.text, super::FILL_HOVER);
                            canvas.round((left, right), y, inner, 4.0 * scale, fill);
                            theme.text
                        }
                        _ => theme.muted,
                    };
                    let text_top = Face::Body.centered(top, tall, scale);
                    self.write(
                        canvas,
                        scale,
                        Face::Body,
                        item,
                        (left + CONTROL_PAD * scale, text_top),
                        color,
                    );
                }
            }
            _ => {}
        }
    }

    /// Карточка темы или стиля в месте `(x, y, width, height)`: выбранная - в кольце 2
    /// `accent`, под указателем - кольцо ярче.
    fn card(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        card: &Card,
        (x, y, width, height): (f32, f32, f32, f32),
        (chosen, hovered, focus): (bool, bool, bool),
    ) {
        let theme = self.theme;
        let radius = 10.0 * scale;
        let top = y.round() as i32;
        let ring = scale.max(1.0);
        let (edge, thick) = match (chosen, hovered) {
            (true, _) => (theme.accent, 2.0 * ring),
            (false, true) => (theme.dim, ring),
            (false, false) => (blend(theme.background, theme.text, 0x26), ring),
        };
        // Кольцо фокуса - вокруг того, что закрашено: у темы это превью без подписи.
        if focus {
            let glow = blend(theme.background, theme.accent, 0x29);
            let tall = if card.code { height } else { 96.0 * scale };
            let edges = (x - 4.0 * scale, x + width + 4.0 * scale);
            let size = (tall + 8.0 * scale) as usize;
            canvas.round(
                edges,
                top - (4.0 * scale) as i32,
                size,
                radius + 4.0 * scale,
                glow,
            );
            let inner = (x - 1.0, x + width + 1.0);
            canvas.round(
                inner,
                top - 1,
                (tall + 2.0) as usize,
                radius + 1.0,
                theme.background,
            );
        }
        let caption_height = 28.0 * scale;
        match card.code {
            // Стиль: образец кода на фоне темы, подпись снизу на фоне острова.
            true => {
                ringed(
                    canvas,
                    (x, x + width),
                    (top, height as usize),
                    (radius, thick),
                    (edge, theme.background),
                );
                let code_height = (height - caption_height - thick) as usize;
                let inner = (x + thick, x + width - thick);
                canvas.round(
                    inner,
                    top + thick as i32,
                    code_height,
                    radius - thick,
                    card.background,
                );
                canvas.fill(
                    inner.0,
                    inner.1,
                    top + thick as i32 + (code_height / 2) as i32,
                    code_height - code_height / 2,
                    card.background,
                );
                let mut clip = canvas.part(
                    x as usize,
                    top.max(0) as usize,
                    (width - thick) as usize,
                    code_height,
                );
                let line = size(16.0, scale);
                for (number, pieces) in card.sample.iter().enumerate() {
                    let mut at = 12.0 * scale;
                    let row_top = (12.0 * scale) as i32 + (number * line) as i32;
                    for (text, color) in pieces {
                        at +=
                            self.write(&mut clip, scale, Face::Small, text, (at, row_top), *color);
                    }
                }
                let line_top = top + (height - caption_height) as i32;
                canvas.fill(
                    inner.0,
                    inner.1,
                    line_top,
                    size(1.0, scale),
                    blend(theme.background, theme.text, HAIR),
                );
                let text_top = Face::Caption.centered(line_top, caption_height as usize, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Caption,
                    &card.name,
                    (x + 12.0 * scale, text_top),
                    theme.text,
                );
                let note = self.measure(Face::Caption, &card.note, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Caption,
                    &card.note,
                    (x + width - 12.0 * scale - note, text_top),
                    theme.dim,
                );
            }
            // Тема: превью 96 с панелью и строками кода её цветами, подпись ниже.
            false => {
                let preview = (96.0 * scale) as usize;
                ringed(
                    canvas,
                    (x, x + width),
                    (top, preview),
                    (radius, thick),
                    (edge, card.background),
                );
                let inner = (x + thick, x + width - thick);
                let panel = width * 0.3;
                canvas.fill(
                    inner.0 + 6.0 * scale,
                    x + panel,
                    top + (16.0 * scale) as i32,
                    preview - (16.0 * scale + thick) as usize,
                    card.chrome,
                );
                let bar = size(3.0, scale);
                for line in 0..5 {
                    let y = top + (22.0 * scale) as i32 + (line * size(8.0, scale)) as i32;
                    let length = [0.6, 0.45, 0.7, 0.5, 0.4][line];
                    canvas.fill(
                        x + 12.0 * scale,
                        x + 12.0 * scale + (panel - 18.0 * scale) * length,
                        y,
                        bar,
                        blend(card.chrome, card.text, 0x60),
                    );
                }
                for (line, pieces) in card.sample.iter().enumerate() {
                    let y = top + (22.0 * scale) as i32 + (line * size(8.0, scale)) as i32;
                    let mut at = x + panel + 8.0 * scale;
                    for (text, color) in pieces {
                        let length = text.chars().count() as f32 * 3.2 * scale;
                        if at + length > x + width - 8.0 * scale {
                            break;
                        }
                        canvas.fill(at, at + length, y, bar, *color);
                        at += length + 3.0 * scale;
                    }
                }
                let caption_top = top + preview as i32 + (8.0 * scale) as i32;
                let mut at = x + 2.0 * scale;
                if chosen {
                    let sign_top = Size::S16.top(caption_top, Face::Body.line(scale), scale);
                    self.icons.draw(
                        canvas,
                        scale,
                        Icon::Check,
                        Size::S16,
                        (at, sign_top),
                        theme.accent,
                    );
                    at += Size::S16.width(scale) + 4.0 * scale;
                }
                let color = if hovered || chosen {
                    theme.text
                } else {
                    theme.muted
                };
                self.write(
                    canvas,
                    scale,
                    Face::Body,
                    &card.name,
                    (at, caption_top),
                    color,
                );
                let note = self.measure(Face::Caption, &card.note, scale);
                let note_top = caption_top + scale as i32;
                self.write(
                    canvas,
                    scale,
                    Face::Caption,
                    &card.note,
                    (x + width - 2.0 * scale - note, note_top),
                    theme.dim,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(control: Control) -> Field {
        Field {
            label: "строка".into(),
            caption: String::new(),
            control,
            act: (),
        }
    }

    #[test]
    fn rows_are_framed_in_runs_and_groups_keep_their_gap() {
        let rows = [
            row(Control::Group),
            row(Control::Toggle(true)),
            row(Control::Toggle(false)),
            row(Control::Note),
            row(Control::Group),
            row(Control::Button("Открыть".into())),
        ];
        let (placed, total) = plan(&rows, 760.0, 1.0);
        assert_eq!(placed[1].framed, Some((true, false)));
        assert_eq!(placed[2].framed, Some((false, true)));
        assert_eq!(placed[5].framed, Some((true, true)));
        assert_eq!(placed[2].top, placed[1].top + ROW);
        assert_eq!(placed[4].top, placed[3].top + NOTE + GROUP_GAP);
        assert_eq!(total, placed[5].top + ROW + BODY_TOP);
    }

    #[test]
    fn spots_are_found_where_they_are_drawn() {
        let card = Card {
            name: "Графит".into(),
            note: "тёмная".into(),
            background: 0,
            chrome: 0,
            text: 0,
            sample: Vec::new(),
            code: false,
        };
        let rows = [
            row(Control::Group),
            row(Control::Cards(vec![card; 7], 0)),
            row(Control::Stepper("13".into(), [false, true])),
            row(Control::Segments(
                vec!["Изменённые строки".into(), "Весь проект".into()],
                0,
            )),
            row(Control::Value("git.example.ru".into())),
        ];
        let sections = ["Вид", "Языки"];
        let form = Form {
            sections: &sections,
            section: 0,
            rows: &rows,
            picked: 1,
            scroll: 0.0,
            file: "~/.config/pepe/settings.conf",
            editing: None,
            shift: (0.0, 0.0),
        };
        let mut painter = Painter::new();
        let mut pixels = vec![0; 1150 * 800];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 1150);
        painter.form(&mut canvas, 1.0, &form);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
        let target = |x: f32, y: f32| {
            (painter.hits().at((f64::from(x), f64::from(y)))).map(|hit| hit.target)
        };
        let spot = |x: f32, y: f32| match target(x, y) {
            Some(Target::Form(spot)) => Some(spot),
            _ => None,
        };
        assert_eq!(spot(40.0, NAV_TOP + 30.0), Some(Spot::Section(1)));
        assert_eq!(spot(40.0, 790.0), Some(Spot::File));
        assert_eq!(spot(1140.0, 10.0), Some(Spot::Close));
        let frame = frame(1150, 1.0);
        let (placed, _) = plan(&rows, frame.column, 1.0);
        let cards_top = HEAD + placed[1].top;
        // Второй ряд карточек: пятая карточка - первая во втором ряду.
        let (per, (width, height)) = grid(&[], frame.column, 1.0);
        assert_eq!(per, 5);
        let second = cards_top + height + CARD_GAP + 5.0;
        assert_eq!(spot(frame.left + 5.0, second), Some(Spot::Row(1, Some(5))));
        // Промежуток между карточками - мимо.
        assert_eq!(spot(frame.left + width + 4.0, cards_top + 5.0), None);
        let stepper = HEAD + placed[2].top + 16.0;
        assert_eq!(placed[2].width, COLUMN);
        let right = frame.left + COLUMN - ROW_PAD;
        assert_eq!(spot(right - 10.0, stepper), Some(Spot::Row(2, Some(1))));
        assert_eq!(
            spot(right - STEPPER + 10.0, stepper),
            Some(Spot::Row(2, Some(0)))
        );
        assert_eq!(spot(frame.left + 30.0, stepper), None);
        let segments = HEAD + placed[3].top + 16.0;
        assert_eq!(spot(right - 20.0, segments), Some(Spot::Row(3, Some(1))));
        // Поле значения у правого края строки; мимо него - сама строка.
        let value = HEAD + placed[4].top + 16.0;
        assert_eq!(target(right - 10.0, value), Some(Target::Field(4)));
        assert_eq!(
            painter.field_spot(4).map(|spot| spot.rect.right()),
            Some(right)
        );
        assert_eq!(spot(frame.left + 30.0, value), Some(Spot::Row(4, None)));
    }

    #[test]
    fn tiles_fill_columns_by_width_and_are_hit_whole() {
        assert_eq!(tiles(200.0, 1.0), (1, 200.0));
        assert_eq!(tiles(900.0, 1.0).0, 3);
        assert_eq!(tiles(2200.0, 1.0), (4, TILE_WIDTH.1));
        assert_eq!(tiles(2200.0, 2.0).0, 4);
        let mut rows = vec![row(Control::Group)];
        rows.extend((0..6).map(|at| row(Control::Tile(at % 2 == 0))));
        rows.push(row(Control::Note));
        let (per, width) = tiles(900.0, 1.0);
        let (placed, _) = plan(&rows, 900.0, 1.0);
        let first = placed[1].top;
        assert_eq!(placed[1].left, 0.0);
        assert_eq!(placed[2].left, width + TILE_GAP.0);
        assert_eq!(placed[1 + per].top, first + TILE + TILE_GAP.1);
        assert_eq!(placed[1 + per].left, 0.0);
        assert_eq!(placed[7].top, placed[6].top + TILE + 8.0);
        assert!(placed[1..7].iter().all(|place| place.framed.is_none()));

        let sections = ["Языки"];
        let form = Form {
            sections: &sections,
            section: 0,
            rows: &rows,
            picked: 1,
            scroll: 0.0,
            file: "",
            editing: None,
            shift: (0.0, 0.0),
        };
        let mut painter = Painter::new();
        let wide = 900 + (NAV + 2.0 * BODY_SIDE) as usize;
        let mut pixels = vec![0; wide * 600];
        let mut canvas = crate::paint::tests::whole(&mut pixels, wide);
        painter.form(&mut canvas, 1.0, &form);
        let left = NAV + BODY_SIDE;
        let spot = |x: f32, y: f32| {
            (painter.hits().at((f64::from(x), f64::from(y)))).map(|hit| hit.target)
        };
        let middle = HEAD + first + TILE / 2.0;
        assert_eq!(
            spot(left + 5.0, middle),
            Some(Target::Form(Spot::Row(1, None)))
        );
        let second = left + width + TILE_GAP.0 + width - 5.0;
        assert_eq!(spot(second, middle), Some(Target::Form(Spot::Row(2, None))));
        let below = HEAD + first + TILE + TILE_GAP.1 + 5.0;
        assert_eq!(
            spot(left + 5.0, below),
            Some(Target::Form(Spot::Row(1 + per, None)))
        );
    }

    #[test]
    fn modal_fits_the_window_with_margins() {
        let area = |width, height, scale| {
            let area = form_area((width, height), scale);
            (area.left, area.top, area.width, area.height)
        };
        assert_eq!(area(1920, 1080, 1.0), (410, 160, 1100, 760));
        assert_eq!(area(800, 600, 1.0), (24, 24, 752, 552));
        assert_eq!(area(1920, 1080, 2.0), (48, 48, 1824, 984));
        assert_eq!(area(1200, 700, 1.5), (36, 36, 1128, 628));
        assert_eq!(area(30, 30, 1.0).2, 0);
    }

    #[test]
    fn modal_covers_the_window_and_its_dim_is_hit() {
        let rows = [row(Control::Toggle(true))];
        let sections = ["Вид", "Языки"];
        let form = Form {
            sections: &sections,
            section: 0,
            rows: &rows,
            picked: 0,
            scroll: 0.0,
            file: "",
            editing: None,
            shift: (0.0, 0.0),
        };
        let mut painter = Painter::new();
        let (width, height) = (1400, 900);
        let mut pixels = vec![0; width * height];
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        painter.form_modal(&mut canvas, 1.0, &form);
        let area = form_area((width, height), 1.0);
        let (left, top) = (area.left as f64, area.top as f64);
        let right = left + area.width as f64;
        let hits = painter.hits();
        let target = |x: f64, y: f64| hits.at((x, y)).map(|hit| hit.target);
        for corner in [(5.0, 5.0), (left - 3.0, top + 50.0), (1395.0, 895.0)] {
            assert_eq!(
                target(corner.0, corner.1),
                Some(Target::Form(Spot::Outside))
            );
            assert_eq!(hits.zone(corner), Some(Zone::Pane));
        }
        let section = top + f64::from(NAV_TOP) + 30.0;
        assert_eq!(
            target(left + 40.0, section),
            Some(Target::Form(Spot::Section(1)))
        );
        assert_eq!(
            target(right - 20.0, top + 18.0),
            Some(Target::Form(Spot::Close))
        );
        // Пустое место модалки - её поверхность: под ней ничего не нажимается.
        assert_eq!(
            target(right - 100.0, top + 600.0),
            Some(Target::Zone(Zone::Pane))
        );
        assert_eq!(hits.aim((right - 100.0, top + 600.0)).hot, Target::Nothing);
        // Угол модалки скруглён: там затемнение, а не заливка.
        let at = |x: usize, y: usize| pixels[y * width + x];
        assert_ne!(at(area.left, area.top), at(area.left + 20, area.top + 20));
    }

    #[test]
    fn reveal_scrolls_only_to_show_the_picked_row() {
        let rows: Vec<Field> = (0..30).map(|_| row(Control::Toggle(false))).collect();
        let area = Area {
            left: 0,
            top: 0,
            width: 1150,
            height: 400,
        };
        let mut painter = Painter::new();
        let (_, view) = painter.form_extent(1.0, &rows, area);
        assert_eq!(view, 400.0 - HEAD);
        let mut list = crate::scroll::List::default();
        let mut reveal = |list: &mut crate::scroll::List, picked| {
            let (from, to) = painter.form_span(1.0, (&rows, picked), area).unwrap();
            list.reveal(f64::from(from), f64::from(to), f64::from(view));
            list.top()
        };
        assert_eq!(reveal(&mut list, 0), 0.0);
        let scroll = reveal(&mut list, 10);
        assert_eq!(scroll, f64::from(BODY_TOP + 11.0 * ROW + 8.0 - view));
        assert_eq!(reveal(&mut list, 9), scroll);
    }
}
