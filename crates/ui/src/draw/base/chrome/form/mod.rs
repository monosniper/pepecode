//! Настройки модалкой посреди окна по доскам "Настройки": затемнение, поднятое окно не больше
//! 1100x760 с полями до края окна; слева разделы и файл настроек, справа шапка раздела и
//! группы по ширине модалки: карточки тем и стилей, короткие переключатели
//! сеткой в 1-4 колонки, строки 32 в рамке колонкой не шире 760 с полями, кнопками и сегментами;
//! раздел "Клавиши" - своим видом (`keys`). Подписи - Onest по измеренной ширине.

use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Area, Canvas, Elevation, Ghost, Icon, Input, Layer, Role, Size, Target, Zone, blend},
    size,
};
use crate::text::{Text, t};

pub use cards::{style_cards, theme_cards};
pub use keys::{
    KeyChipView, KeyLine, KeyRow, KeySearch, KeySpot, KeysView, keys_extent, keys_span,
};
pub use keys_popup::{KeyPopup, Verdict, VerdictTone};
pub use layout::form_area;
use layout::{frame, plan};

mod card;
mod cards;
pub(crate) mod control;
pub(crate) mod keys;
pub(crate) mod keys_popup;
pub(crate) mod layout;
mod row;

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
    /// Значок "на месте" (галочка) или "не хватает" (предупреждение); нажимается вся строка.
    Mark(bool),
    /// Карточки тем или стилей и номер выбранной.
    Cards(Vec<Card>, usize),
}

/// Карточка темы или стиля подсветки.
#[derive(Debug, Clone)]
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
    /// Строка раздела и часть в ней.
    Row(usize, Option<Part>),
    /// Кнопка закрытия в шапке.
    Close,
    /// Путь файла настроек внизу разделов.
    File,
    /// Затемнение вокруг модалки.
    Outside,
    /// Шапка: за неё модалку тянут.
    Head,
    /// Место вкладки "Клавиши".
    Keys(KeySpot),
}

/// Часть строки раздела.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Карточка или сегмент с этим номером.
    Pick(usize),
    /// "−" у значения.
    Less,
    /// "+" у значения.
    More,
}

/// Содержимое раздела: строки или вкладка "Клавиши" со своим видом.
pub enum Body<'a, A> {
    Rows(&'a [Field<A>]),
    Keys(&'a KeysView),
}

/// Экран настроек для отрисовки: разделы и выбранный, содержимое раздела и выбранная строка,
/// сдвиг колонки, путь файла настроек.
pub struct Form<'a, A> {
    pub sections: &'a [&'a str],
    pub section: usize,
    pub body: Body<'a, A>,
    /// Сколько первых строк закреплено над прокручиваемой колонкой.
    pub pinned: usize,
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
pub(crate) const NAV: f32 = 272.0;
/// Модалка не больше 1100x760, поля до края окна 24.
pub(crate) const MODAL: (f32, f32) = (1100.0, 760.0);
pub(crate) const MODAL_MARGIN: f32 = 24.0;
pub(crate) const NAV_PAD: f32 = 12.0;
pub(crate) const NAV_ROW: f32 = 24.0;
pub(crate) const NAV_TOP: f32 = 46.0;
pub(crate) const FOOT: f32 = 68.0;
pub(crate) const HEAD: f32 = 36.0;
pub(crate) const BODY_TOP: f32 = 24.0;
pub(crate) const BODY_SIDE: f32 = 32.0;
/// Поле под закреплёнными строками раздела до черты.
pub(crate) const PINNED_GAP: f32 = 12.0;
pub(crate) const COLUMN: f32 = 760.0;
/// Высота строки настроек при масштабе 1.
pub const ROW: f32 = 32.0;
pub(crate) const ROW_PAD: f32 = 12.0;
pub(crate) const TILE: f32 = 28.0;
pub(crate) const TILE_WIDTH: (f32, f32) = (240.0, 340.0);
pub(crate) const TILE_GAP: (f32, f32) = (12.0, 2.0);
pub(crate) const TILES: usize = 4;
pub(crate) const GROUP_GAP: f32 = 24.0;
pub(crate) const GROUP_HEAD: f32 = 26.0;
pub(crate) const NOTE: f32 = 20.0;
pub(crate) const THEME_CARD: (f32, f32) = (134.0, 158.0);
pub(crate) const STYLE_CARD: (f32, f32) = (181.0, 148.0);
pub(crate) const CARD_GAP: f32 = 12.0;
/// Высота контрола в строке (`control-sm`), переключатель 28x16, поле не уже 120, значение с кнопками 100.
pub(crate) const CONTROL: f32 = 24.0;
pub(crate) const SWITCH: (f32, f32) = (28.0, 16.0);
pub(crate) const VALUE_MIN: f32 = 120.0;
pub(crate) const STEPPER: f32 = 100.0;
pub(crate) const CONTROL_PAD: f32 = 12.0;
/// Волосяная черта (`line-hair`): доля текста поверх фона.
pub(crate) const HAIR: u32 = 0x17;

/// Высота прокручиваемой колонки раздела (строки после `pinned` закреплённых) и видимая её часть:
/// по ним ограничивается сдвиг.
pub fn form_extent<A>(scale: f32, (rows, pinned): (&[Field<A>], usize), area: Area) -> (f32, f32) {
    let frame = frame(area.width, scale);
    let (head, rest) = rows.split_at(pinned.min(rows.len()));

    (
        plan(rest, frame.column, scale).1,
        area.height as f32 - frame.body - pinned_height(head, frame.column, scale),
    )
}

/// Отрезок прокручиваемой колонки, видный целиком, когда видна строка `picked` с полями 8;
/// у закреплённой строки - `None`.
pub fn form_span<A>(
    scale: f32,
    (rows, pinned, picked): (&[Field<A>], usize, usize),
    area: Area,
) -> Option<(f32, f32)> {
    let frame = frame(area.width, scale);
    let (placed, _) = plan(rows.get(pinned..)?, frame.column, scale);
    let row = placed.get(picked.checked_sub(pinned)?)?;

    Some((row.top - 8.0 * scale, row.top + row.height + 8.0 * scale))
}

/// Сдвиг `shift` модалки настроек в окне `window` при масштабе `scale` после упора в края окна.
pub fn form_shift(window: (usize, usize), scale: f32, shift: (f32, f32)) -> (f32, f32) {
    let area = form_area(window, scale);
    let middle = Rect {
        left: area.left as f32,
        top: area.top as i32,
        width: area.width as f32,
        height: area.height,
    };

    crate::draw::base::chrome::modal::moved(middle, shift, window).1
}

impl Painter {
    /// Рисует модалку настроек `form` посреди окна `whole` (со сдвигом) над затемнением: под ней
    /// ничего не наводится, щелчок по затемнению - `Spot::Outside`. Возвращает сдвиг после упора
    /// в края окна.
    /// В карте попаданий: затемнение - `Spot::Outside`, элементы модалки - `Target::Form` со своими
    /// ролями.
    pub fn form_modal<A>(&mut self, whole: &mut Canvas, scale: f32, form: &Form<A>) -> (f32, f32) {
        let window = (whole.area.width, whole.area.height);
        let area = form_area(window, scale);
        let middle = Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        let (moved, shift) = crate::draw::base::chrome::modal::moved(middle, form.shift, window);
        let area = Area {
            left: moved.left as usize,
            top: moved.top as usize,
            ..area
        };
        let canvas = &mut whole.above(Layer::Modal);
        self.zone(canvas, Zone::Pane, Role::Area);
        let rect = Rect {
            left: area.left as f32,
            top: area.top as i32,
            width: area.width as f32,
            height: area.height,
        };
        self.backdrop(canvas, scale, rect, Target::Form(Spot::Outside));
        self.hit(canvas, rect, Target::Zone(Zone::Pane), Role::Area);
        self.shadow(canvas, scale, rect, Elevation::High);
        let ring = size(1.0, scale);
        let wide = (rect.left - ring as f32, rect.right() + ring as f32);
        let radius = Elevation::High.radius() * scale + ring as f32;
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
        let radius = Elevation::High.radius() * scale;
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
            t(Text::Settings),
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
                _ if chosen => Some(crate::draw::base::on_frame(
                    &theme,
                    crate::draw::base::FILL_SELECTED,
                )),
                _ if hover == Some(Spot::Section(index)) => Some(crate::draw::base::on_frame(
                    &theme,
                    crate::draw::base::FILL_HOVER,
                )),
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
        self.hit(canvas, file_spot, target, Role::Link);
        canvas.fill(0.0, frame.nav, foot as i32, size(1.0, scale), theme.hair);
        let caption_top = foot as i32 + (12.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Caption,
            t(Text::StoredInFile),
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

        // Закреплённые строки под шапкой, под ними черта и колонка раздела, сдвинутая на
        // `scroll`.
        let body = frame.body as usize;
        match form.body {
            Body::Rows(rows) => {
                let (head, rest) = rows.split_at(form.pinned.min(rows.len()));
                let pinned = pinned_height(head, frame.column, scale) as usize;
                let mut column = canvas.part(
                    0,
                    body + pinned,
                    width,
                    height.saturating_sub(body + pinned),
                );
                let shift = form.scroll;
                self.form_rows(
                    &mut column,
                    scale,
                    (frame, hover),
                    (form, rest, head.len(), shift),
                );
                let mut top = canvas.part(0, body, width, pinned);
                self.form_rows(&mut top, scale, (frame, hover), (form, head, 0, 0.0));
                if pinned > 0 {
                    let line = (body + pinned) as i32 - size(1.0, scale) as i32;
                    canvas.fill(frame.nav, width as f32, line, size(1.0, scale), theme.hair);
                }
            }
            Body::Keys(view) => self.keys(canvas, scale, frame, (view, form.scroll)),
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
            t(Text::AppliedAtOnce),
            (x + wide + 8.0 * scale, note_top),
            theme.dim,
        );
        let grip = crate::draw::base::Rect {
            left: 0.0,
            top: 0,
            width: width as f32,
            height: body,
        };
        self.hit(canvas, grip, Target::Form(Spot::Head), Role::Drag);
        let side = 24.0 * scale;
        let close = crate::draw::base::Rect {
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
        self.icon_button(canvas, scale, (Icon::X, theme.dim), ghost, false);
    }

    /// Рисует строки `rows` раздела с номерами от `first`, сдвинутые вверх на `shift`.
    fn form_rows<A>(
        &mut self,
        column: &mut Canvas,
        scale: f32,
        (frame, hover): (layout::Frame, Option<Spot>),
        (form, rows, first, shift): (&Form<A>, &[Field<A>], usize, f32),
    ) {
        let theme = self.theme;
        let (placed, _) = plan(rows, frame.column, scale);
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
                    column.ringed(
                        edges,
                        (from.round() as i32, tall),
                        (10.0 * scale, scale.max(1.0)),
                        (hair, theme.background),
                    );
                }
            }
        }
        for (at, (row, place)) in rows.iter().zip(&placed).enumerate() {
            let index = first + at;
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
                column,
                scale,
                frame,
                (index, row, top, place),
                (picked, part, editing),
            );
        }
    }
}

/// Высота закреплённых строк `head` с полем сверху и `PINNED_GAP` снизу; без них - 0.
pub(crate) fn pinned_height<A>(head: &[Field<A>], column: f32, scale: f32) -> f32 {
    match head.is_empty() {
        true => 0.0,
        false => plan(head, column, scale).1 - (BODY_TOP - PINNED_GAP) * scale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use layout::form_area;
    use layout::frame;
    use layout::grid;
    use layout::plan;
    use layout::tiles;

    pub(super) fn row(control: Control) -> Field {
        Field {
            label: "строка".into(),
            caption: String::new(),
            control,
            act: (),
        }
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
            body: Body::Rows(&rows),
            pinned: 0,
            picked: 1,
            scroll: 0.0,
            file: "~/.config/pepe/settings.conf",
            editing: None,
            shift: (0.0, 0.0),
        };
        let mut painter = Painter::new();
        let mut pixels = vec![0; 1150 * 800];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, 1150);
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
        assert_eq!(
            spot(frame.left + 5.0, second),
            Some(Spot::Row(1, Some(Part::Pick(5))))
        );
        // Промежуток между карточками - мимо.
        assert_eq!(spot(frame.left + width + 4.0, cards_top + 5.0), None);
        let stepper = HEAD + placed[2].top + 16.0;
        assert_eq!(placed[2].width, COLUMN);
        let right = frame.left + COLUMN - ROW_PAD;
        assert_eq!(
            spot(right - 10.0, stepper),
            Some(Spot::Row(2, Some(Part::More)))
        );
        assert_eq!(
            spot(right - STEPPER + 10.0, stepper),
            Some(Spot::Row(2, Some(Part::Less)))
        );
        assert_eq!(spot(frame.left + 30.0, stepper), None);
        let segments = HEAD + placed[3].top + 16.0;
        assert_eq!(
            spot(right - 20.0, segments),
            Some(Spot::Row(3, Some(Part::Pick(1))))
        );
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
            body: Body::Rows(&rows),
            pinned: 0,
            picked: 1,
            scroll: 0.0,
            file: "",
            editing: None,
            shift: (0.0, 0.0),
        };
        let mut painter = Painter::new();
        let wide = 900 + (NAV + 2.0 * BODY_SIDE) as usize;
        let mut pixels = vec![0; wide * 600];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, wide);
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
            body: Body::Rows(&rows),
            pinned: 0,
            picked: 0,
            scroll: 0.0,
            file: "",
            editing: None,
            shift: (0.0, 0.0),
        };
        let mut painter = Painter::new();
        let (width, height) = (1400, 900);
        let mut pixels = vec![0; width * height];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, width);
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
        assert_eq!(
            hits.pointer_hit((right - 100.0, top + 600.0)).hot,
            Target::Nothing
        );
        // Угол модалки скруглён: там затемнение, а не заливка.
        let at = |x: usize, y: usize| pixels[y * width + x];
        assert_ne!(at(area.left, area.top), at(area.left + 20, area.top + 20));
    }

    #[test]
    fn picked_row_span_has_margins_of_8() {
        let rows: Vec<Field> = (0..30).map(|_| row(Control::Toggle(false))).collect();
        let area = Area {
            left: 0,
            top: 0,
            width: 1150,
            height: 400,
        };
        let (_, view) = form_extent(1.0, (&rows, 0), area);
        assert_eq!(view, 400.0 - HEAD);
        let span = |picked| form_span(1.0, (&rows, 0, picked), area).unwrap();
        assert_eq!(span(0).0, BODY_TOP - 8.0);
        assert_eq!(
            span(10),
            (BODY_TOP + 10.0 * ROW - 8.0, BODY_TOP + 11.0 * ROW + 8.0)
        );
        assert_eq!(span(30 - 1).1, BODY_TOP + 30.0 * ROW + 8.0);
    }

    #[test]
    fn pinned_rows_stay_above_the_scrolled_column() {
        let mut rows = vec![row(Control::Value(String::new())), row(Control::Group)];
        rows.extend((0..30).map(|_| row(Control::Toggle(false))));
        let area = Area {
            left: 0,
            top: 0,
            width: 1150,
            height: 500,
        };
        let mut painter = Painter::new();
        let pinned = BODY_TOP + ROW + PINNED_GAP;
        let (total, view) = form_extent(1.0, (&rows, 1), area);
        assert_eq!(view, 500.0 - HEAD - pinned);
        assert_eq!(total, plan(&rows[1..], frame(1150, 1.0).column, 1.0).1);
        assert_eq!(form_span(1.0, (&rows, 1, 0), area), None);
        assert_eq!(
            form_span(1.0, (&rows, 1, 1), area).unwrap().0,
            BODY_TOP - 8.0
        );
        let sections = ["Клавиши"];
        let mut form = Form {
            sections: &sections,
            section: 0,
            body: Body::Rows(&rows),
            pinned: 1,
            picked: 0,
            scroll: 0.0,
            file: "",
            editing: None,
            shift: (0.0, 0.0),
        };
        let frame = frame(1150, 1.0);
        let at = |painter: &Painter, y: f32| {
            let hit = painter
                .hits()
                .at((f64::from(frame.left + 30.0), f64::from(y)));
            hit.map(|hit| hit.target)
        };
        let field = HEAD + BODY_TOP + 16.0;
        let first = HEAD + pinned + BODY_TOP + GROUP_HEAD + 16.0;
        for scroll in [0.0, 200.0] {
            form.scroll = scroll;
            let mut pixels = vec![0; 1150 * 500];
            let mut canvas = crate::draw::base::tests::whole(&mut pixels, 1150);
            painter.form(&mut canvas, 1.0, &form);
            // Закреплённая строка на месте при любом сдвиге; под ней - не строки колонки.
            assert_eq!(at(&painter, field), Some(Target::Form(Spot::Row(0, None))));
            assert_eq!(at(&painter, HEAD + pinned - 4.0), None);
            let moved = ((scroll / ROW) as usize).min(29);
            let row = Target::Form(Spot::Row(2 + moved, None));
            assert_eq!(
                at(&painter, first + (moved as f32 * ROW - scroll)),
                Some(row)
            );
        }
    }
}
