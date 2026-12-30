//! Строка статуса: сведения по своим местам, сообщение и фоновая работа. Что где стоит и что уступает
//! место в тесной строке, решается только здесь. Что под указателем, определяется по той же
//! раскладке, по которой строка нарисована.

use super::{GhostButton, Painter, Run, field::INLINE_FIELD_HEIGHT};
use crate::{
    draw::{FILL_ACTIVE, FILL_HOVER, Face, Fit, Icon, Item, Rect, Row, Size},
    text::Wording,
};

/// Высота строки статуса при масштабе 1 (`size-statusbar`).
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
/// Размеры при масштабе 1: отступ текста от краёв и промежуток между пунктами.
const PAD: f32 = 12.0;
const GAP: f32 = 12.0;
/// Подложка нажимаемого пункта: поле справа и слева от текста, скругление и высота.
const ITEM_PAD: f32 = 6.0;
const ITEM_RADIUS: f32 = 4.0;
const ITEM: f32 = INLINE_FIELD_HEIGHT;
/// Сторона крестика, который останавливает работу, и его отступ от её подписи.
const STOP: f32 = INLINE_FIELD_HEIGHT;
const STOP_GAP: f32 = ITEM_PAD;
/// Промежутки: после значка счётчика, запроса и сообщения.
const COUNTER_GAP: f32 = 4.0;
const REQUEST_GAP: f32 = 6.0;
const NOTICE_GAP: f32 = 6.0;
/// Промежуток между меткой об обновлении и сведениями о тексте.
const MARK_GAP: f32 = 14.0;
/// Точка у языка с сервером: сторона и отступ от названия.
const DOT: f32 = 6.0;
const DOT_GAP: f32 = 6.0;
/// Кольцо хода работы: радиус, толщина, промежуток до подписи и от неё до процентов, доля оборота у
/// кольца без процентов и число кадров вращения.
const RING: (f32, f32) = (5.0, 1.5);
const RING_ROOM: f32 = 12.0;
const RING_GAP: f32 = 6.0;
const PERCENT_GAP: f32 = 4.0;
const SPIN_SWEEP: f32 = 0.25;
const SPIN_FRAMES: usize = 12;
/// Ход скачивания: полоса (ширина и высота) и промежуток между частями.
const DOWNLOAD_BAR: (f32, f32) = (48.0, 3.0);
const DOWNLOAD_GAP: f32 = 6.0;

/// Тон сообщения: в строке статуса и в уведомлении.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    #[default]
    Plain,
    /// Работа сделана: галочка цвета `success`.
    Done,
    /// Сделано, но не всё так, как ждут: цвет `warning`.
    Warning,
    /// Отказ или ошибка: цвет `error` и значок.
    Error,
}

/// Чем показан ход работы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkLook {
    /// Кольцо, которое заполняется или вращается.
    Ring,
    /// Значок скачивания, полоса и проценты.
    Download,
}

/// Сообщение строки статуса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusNotice<'a> {
    pub text: &'a str,
    pub tone: Tone,
    /// На сообщение нажимают.
    pub is_clickable: bool,
}

/// Идущая работа.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusWork<'a> {
    pub label: &'a str,
    pub look: WorkLook,
    pub percent: Option<u64>,
    /// Кадр вращения кольца, если процентов нет.
    pub spinner_frame: usize,
    /// Есть крестик, который её останавливает.
    pub can_stop: bool,
}

/// Место сведений в строке, слева направо. Сообщение и работа стоят после `Request`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StatusSlot {
    Path,
    /// Число ошибок и число предупреждений.
    Errors,
    Warnings,
    /// Открытый запрос на слияние.
    Request,
    /// Метка об обновлении редактора.
    UpdateMark,
    Selection,
    Language,
    Encoding,
    /// Перевод строки и отступ.
    TextLayout,
    /// Сведения о просмотре: размер, масштаб, длительность.
    Viewer,
    /// Где стоит курсор или какая страница видна.
    Position,
}

/// Одно из сведений строки: его место и готовые слова. Как оно выглядит, решает место.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusPart {
    pub slot: StatusSlot,
    pub text: Wording,
    /// Перед текстом стоит точка работающего сервера.
    pub has_dot: bool,
    pub is_clickable: bool,
    /// Список, который часть открывает, раскрыт.
    pub is_open: bool,
}

impl StatusPart {
    /// Сведения, которые только показывают.
    pub fn new(slot: StatusSlot, text: impl Into<Wording>) -> Self {
        StatusPart {
            slot,
            text: text.into(),
            has_dot: false,
            is_clickable: false,
            is_open: false,
        }
    }

    pub fn clickable(self) -> Self {
        StatusPart {
            is_clickable: true,
            ..self
        }
    }
}

/// Что показывает строка статуса.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusBarView<'a> {
    /// Сведения в любом порядке, не больше одного на место.
    pub parts: Vec<&'a StatusPart>,
    pub notice: Option<StatusNotice<'a>>,
    pub work: Option<StatusWork<'a>>,
}

/// Нажимаемая часть строки статуса.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusSpot {
    Notice,
    /// Ход работы, которую можно остановить.
    Work,
    StopWork,
    Part(StatusSlot),
}

/// Часть с составленным текстом.
struct ShownPart {
    slot: StatusSlot,
    text: String,
    has_dot: bool,
    is_clickable: bool,
    is_open: bool,
}

/// Пункт справа на своём месте: номер части, края текста и всего пункта вместе с точкой.
struct ItemPlace {
    index: usize,
    text: (f32, f32),
    left: f32,
}

/// Раскладка строки статуса; места отсчитываются от её угла.
pub struct StatusBarLayout {
    width: f32,
    height: usize,
    /// Сведения по порядку мест.
    parts: Vec<ShownPart>,
    /// Края частей слева направо; часть, которой нет, пуста.
    path: (f32, f32),
    counters_left: f32,
    request: (f32, f32),
    notice: (f32, f32),
    /// Поместилось ли сообщение целиком.
    is_notice_whole: bool,
    work: (f32, f32),
    mark: Option<(f32, f32)>,
    items: Vec<ItemPlace>,
    position: (f32, f32),
    /// Нажимаемые части; крестик раньше хода работы, в участке которого лежит.
    spots: Vec<(StatusSpot, Rect)>,
}

impl StatusBarLayout {
    /// Раскладывает строку размера `(width, height)`: слева путь, счётчики замечаний, открытый
    /// запрос, сообщение и ход работы, справа метка об обновлении, пункты и место курсора. Ход
    /// стоит последним, чтобы ни он, ни его крестик не двигали соседей. В тесной строке
    /// укорачиваются путь, запрос, сообщение и подпись работы, а если мало и этого, пропадают
    /// пункты справа, начиная с левых: место есть всегда у счётчиков, хода работы и курсора.
    pub fn new(
        painter: &Painter,
        view: &StatusBarView,
        (width, height): (usize, usize),
    ) -> StatusBarLayout {
        let scale = painter.style.scale;
        let parts = shown_parts(&view.parts);
        let text_of = |slot| {
            let part = parts.iter().find(|part| part.slot == slot);

            part.map(|part| &*part.text).filter(|text| !text.is_empty())
        };
        let (width, gap) = (width as f32, painter.scaled(GAP));
        let mut left = painter.scaled(PAD).min(width);
        let counters_width = counters_width(painter, &parts);
        let work_width = (view.work).map_or(0.0, |work| work_width(painter, work) + gap);
        let position_right = (width - painter.scaled(PAD)).max(left);
        // Месту курсора - не больше половины того, что не занято счётчиками.
        let position_room = (position_right - left - counters_width).max(0.0);
        let position_width =
            text_of(StatusSlot::Position).map_or(0.0, |text| painter.width(Face::Caption, text));
        let position_left = position_right - position_width.min(position_room / 2.0);
        let position = (position_left.min(position_right), position_right);

        let mut spots = Vec::new();
        let min_left = left + counters_width + work_width;
        let items = place_items(painter, &parts, (min_left, position.0));
        for place in &items {
            let part = &parts[place.index];
            if !part.is_clickable {
                continue;
            }
            let (padding, item_height) = (painter.scaled(ITEM_PAD), scale.size(ITEM));
            spots.push((
                StatusSpot::Part(part.slot),
                Rect {
                    left: place.left - padding,
                    top: (height as i32 - item_height as i32) / 2,
                    width: place.text.1 - place.left + 2.0 * padding,
                    height: item_height,
                },
            ));
        }
        let items_left = items.last().map_or(position.0, |place| place.left);
        let whole_height = |edges: (f32, f32)| Rect {
            left: edges.0,
            top: 0,
            width: edges.1 - edges.0,
            height,
        };
        let mark = text_of(StatusSlot::UpdateMark).map(|label| {
            let right = items_left - painter.scaled(MARK_GAP);

            (right - painter.update_mark_width(label), right)
        });
        // Метке, которой мало места, его не дают счётчики и ход работы.
        let mark = mark.filter(|(mark_left, _)| *mark_left >= min_left);
        let mark_spot = StatusSpot::Part(StatusSlot::UpdateMark);
        spots.extend(mark.map(|edges| (mark_spot, whole_height(edges))));

        // Левая часть кончается перед правой, а сообщение - перед ходом работы.
        let limit = mark.map_or(items_left, |edges| edges.0) - gap;
        let work_left = limit - work_width;
        let fitted =
            |left: f32, width: f32, limit: f32| (left, (left + width).min(limit).max(left));
        let path_width =
            text_of(StatusSlot::Path).map_or(0.0, |text| painter.width(Face::Caption, text));
        let path = fitted(left, path_width, work_left - counters_width - gap);
        if path_width > 0.0 {
            left = path.1 + gap;
        }
        let counters_left = left;
        left += counters_width;
        let request = text_of(StatusSlot::Request).map_or((left, left), |request| {
            let icon_room = scale.icon(Size::S16) + painter.scaled(REQUEST_GAP);
            let request_width = icon_room + painter.width(Face::Small, request);
            let edges = fitted(left, request_width, work_left);
            left = edges.1 + gap;

            edges
        });
        let mut is_notice_whole = true;
        let notice = view.notice.map_or((left, left), |notice| {
            let icon_room = match notice.tone {
                Tone::Plain => 0.0,
                Tone::Done | Tone::Warning | Tone::Error => {
                    scale.icon(Size::S16) + painter.scaled(NOTICE_GAP)
                }
            };
            let notice_width = icon_room + painter.width(Face::Caption, notice.text);
            let edges = fitted(left, notice_width, work_left);
            is_notice_whole = left + notice_width <= work_left;
            if notice.is_clickable {
                spots.push((StatusSpot::Notice, whole_height(edges)));
            }
            left = edges.1 + gap;

            edges
        });
        let work = view.work.map_or((left, left), |work| {
            let edges = fitted(left, work_width - gap, limit);
            if work.can_stop {
                let side = scale.size(STOP);
                let stop = Rect {
                    left: edges.1 + painter.scaled(STOP_GAP),
                    top: (height as i32 - side as i32) / 2,
                    width: side as f32,
                    height: side,
                };
                // Между ходом и крестиком просвета нет: по дороге к нему крестик не пропадает.
                let work_rect = whole_height((edges.0, stop.right()));
                spots.insert(0, (StatusSpot::Work, work_rect));
                spots.insert(0, (StatusSpot::StopWork, stop));
            }

            edges
        });

        StatusBarLayout {
            width,
            height,
            path,
            counters_left,
            request,
            notice,
            is_notice_whole,
            work,
            mark,
            items,
            position,
            spots,
            parts,
        }
    }

    /// Нажимаемая часть под точкой `at` от угла строки.
    pub fn under(&self, at: (f64, f64)) -> Option<StatusSpot> {
        let mut spots = self.spots.iter();

        spots.find_map(|(spot, rect)| rect.contains(at).then_some(*spot))
    }

    /// Видно ли сообщение целиком: у обрезанного подсказка - его полный текст.
    pub fn is_notice_whole(&self) -> bool {
        self.is_notice_whole
    }

    /// Место части `spot`.
    pub fn rect(&self, spot: StatusSpot) -> Option<Rect> {
        let mut spots = self.spots.iter();

        spots.find_map(|(it, rect)| (*it == spot).then_some(*rect))
    }

    /// Рисует строку; `hovered` - часть под указателем.
    pub fn paint(&self, painter: &mut Painter, view: &StatusBarView, hovered: Option<StatusSpot>) {
        let theme = painter.style.theme;
        painter
            .out
            .fill((0.0, self.width), 0, self.height, theme.chrome);
        if let Some(path) = self.text(StatusSlot::Path) {
            let path = (Face::Caption, path);
            painter.write_row(path, self.row(self.path), Fit::CutStart, theme.dim);
        }
        self.paint_counters(painter);
        if let Some(request) = self.text(StatusSlot::Request) {
            let text_left = self.paint_icon(painter, Icon::Merge, self.request, theme.muted)
                + painter.scaled(REQUEST_GAP);
            let row = self.row((text_left, self.request.1));
            painter.write_row((Face::Small, request), row, Fit::CutEnd, theme.muted);
        }
        if let Some(notice) = view.notice {
            self.paint_notice(painter, notice);
        }
        if let Some(work) = view.work {
            match work.look {
                WorkLook::Ring => self.paint_ring(painter, work),
                WorkLook::Download => self.paint_download(painter, work),
            }
        }
        if let Some(position) = self.text(StatusSlot::Position) {
            let position = (Face::Caption, position);
            painter.write_row(position, self.row(self.position), Fit::CutEnd, theme.accent);
        }
        for place in &self.items {
            self.paint_item(painter, &self.parts[place.index], place, hovered);
        }
        if let Some((label, edges)) = self.text(StatusSlot::UpdateMark).zip(self.mark) {
            let is_hovered = hovered == Some(StatusSpot::Part(StatusSlot::UpdateMark));
            painter.update_mark(label, (edges.0, self.height), is_hovered);
        }
        // Место под крестик не занято: в тесной строке он ложится поверх пунктов справа.
        self.paint_stop(painter, hovered);
    }

    fn text(&self, slot: StatusSlot) -> Option<&str> {
        let part = self.parts.iter().find(|part| part.slot == slot);

        part.map(|part| &*part.text)
    }

    fn row(&self, edges: (f32, f32)) -> Row {
        let inside = |x: f32| x.clamp(0.0, self.width);

        ((inside(edges.0), inside(edges.1)), 0, self.height)
    }

    /// Рисует значок в начале части с краями `edges`, если он в неё помещается; возвращает правый
    /// край значка.
    fn paint_icon(&self, painter: &mut Painter, icon: Icon, edges: (f32, f32), color: u32) -> f32 {
        let right = edges.0 + painter.style.scale.icon(Size::S16);
        if right <= edges.1 {
            painter.icon(icon, Size::S16, (edges.0, 0, self.height), color);
        }

        right
    }

    fn paint_counters(&self, painter: &mut Painter) {
        let theme = painter.style.theme;
        let mut left = self.counters_left;
        for (slot, icon, color) in [
            (StatusSlot::Errors, Icon::Error, theme.error),
            (StatusSlot::Warnings, Icon::Warning, theme.warning),
        ] {
            let Some(count) = self.text(slot) else {
                continue;
            };
            let right = left + counter_width(painter, count);
            let text_left =
                self.paint_icon(painter, icon, (left, right), color) + painter.scaled(COUNTER_GAP);
            let row = self.row((text_left, right));
            painter.write_row((Face::Caption, count), row, Fit::CutEnd, theme.muted);
            left = right + painter.scaled(GAP);
        }
    }

    fn paint_notice(&self, painter: &mut Painter, notice: StatusNotice) {
        let theme = painter.style.theme;
        let (icon, color) = match notice.tone {
            Tone::Plain => (None, theme.muted),
            Tone::Error => (Some((Icon::Error, theme.error)), theme.error),
            Tone::Done => (Some((Icon::Check, theme.success)), theme.muted),
            Tone::Warning => (Some((Icon::Warning, theme.warning)), theme.muted),
        };
        let text_left = icon.map_or(self.notice.0, |(icon, icon_color)| {
            self.paint_icon(painter, icon, self.notice, icon_color) + painter.scaled(NOTICE_GAP)
        });
        let row = self.row((text_left, self.notice.1));
        painter.write_row((Face::Caption, notice.text), row, Fit::CutEnd, color);
    }

    /// Рисует кольцо хода работы, подпись и проценты. Если процентов нет, кольцо вращается.
    fn paint_ring(&self, painter: &mut Painter, work: StatusWork) {
        let (left, right) = self.work;
        let muted = painter.style.theme.muted;
        let (from, sweep) = match work.percent {
            Some(percent) => (0.0, percent.min(100) as f32 / 100.0),
            None => {
                let frame = work.spinner_frame % SPIN_FRAMES;

                (frame as f32 / SPIN_FRAMES as f32, SPIN_SWEEP)
            }
        };
        let track_color = painter.style.on_chrome(FILL_ACTIVE);
        for (from, sweep, color) in [(0.0, 1.0, track_color), (from, sweep, muted)] {
            painter.out.push(Item::Ring {
                center: (
                    left + painter.scaled(RING_ROOM) / 2.0,
                    self.height as f32 / 2.0,
                ),
                radius: painter.scaled(RING.0),
                thick: painter.scaled(RING.1),
                from,
                sweep,
                color,
            });
        }
        let label_left = left + painter.scaled(RING_ROOM + RING_GAP);
        let percent = percent_label(work);
        let percent_room = percent_room(painter, &percent);
        let row = self.row((label_left, right - percent_room));
        let label_width = painter.write_row((Face::Caption, work.label), row, Fit::CutEnd, muted);
        let percent_left = label_left + label_width + painter.scaled(PERCENT_GAP);
        let row = self.row((percent_left, right));
        painter.write_row((Face::Small, &percent), row, Fit::CutEnd, muted);
    }

    /// Рисует ход скачивания: значок, подпись, полосу и проценты.
    fn paint_download(&self, painter: &mut Painter, work: StatusWork) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let (gap, color) = (painter.scaled(DOWNLOAD_GAP), theme.muted);
        let label_left = self.paint_icon(painter, Icon::Download, self.work, color) + gap;
        let percent = percent_label(work);
        let percent_width = painter.width(Face::Small, &percent);
        let (width, bar_height) = (painter.scaled(DOWNLOAD_BAR.0), scale.size(DOWNLOAD_BAR.1));
        let label_right = self.work.1 - width - percent_width - 2.0 * gap;
        // На подпись и полосу места нет: остаётся доля.
        if label_right <= label_left {
            let row = self.row((label_left.min(self.work.1), self.work.1));
            painter.write_row((Face::Small, &percent), row, Fit::CutEnd, color);

            return;
        }
        let row = self.row((label_left, label_right));
        let label_width = painter.write_row((Face::Caption, work.label), row, Fit::CutEnd, color);
        let left = label_left + label_width + gap;
        let rows = ((self.height as i32 - bar_height as i32) / 2, bar_height);
        let radius = bar_height as f32 / 2.0;
        let track = painter.style.on_chrome(FILL_ACTIVE);
        painter.out.round((left, left + width), rows, radius, track);
        let percent_value = work.percent.unwrap_or(0).min(100);
        if percent_value > 0 {
            let done_right = left + width * percent_value as f32 / 100.0;
            painter
                .out
                .round((left, done_right), rows, radius, theme.dim);
        }
        let percent_left = left + width + gap;
        let row = self.row((percent_left, percent_left + percent_width));
        painter.write_row((Face::Small, &percent), row, Fit::CutEnd, color);
    }

    fn paint_item(
        &self,
        painter: &mut Painter,
        item: &ShownPart,
        place: &ItemPlace,
        hovered: Option<StatusSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let mut color = theme.muted;
        let spot = StatusSpot::Part(item.slot);
        if let Some(rect) = self.rect(spot)
            && (hovered == Some(spot) || item.is_open)
        {
            painter.out.round(
                (rect.left, rect.right()),
                (rect.top, rect.height),
                painter.scaled(ITEM_RADIUS),
                painter.style.on_chrome(FILL_HOVER),
            );
            color = theme.text;
        }
        let text = (Face::Caption, &*item.text);
        painter.write_row(text, self.row(place.text), Fit::CutEnd, color);
        if item.has_dot {
            let side = scale.size(DOT);
            let top = (self.height as i32 - side as i32) / 2;
            let edges = (place.left, place.left + side as f32);
            painter
                .out
                .round(edges, (top, side), side as f32, theme.success);
        }
    }

    /// Рисует крестик, если указатель на нём или на ходе работы.
    fn paint_stop(&self, painter: &mut Painter, hovered: Option<StatusSpot>) {
        let is_hovered = hovered == Some(StatusSpot::StopWork);
        let Some(rect) = (self.rect(StatusSpot::StopWork))
            .filter(|_| is_hovered || hovered == Some(StatusSpot::Work))
        else {
            return;
        };
        let theme = painter.style.theme;
        let edges = (rect.left, rect.right());
        let radius = painter.scaled(ITEM_RADIUS);
        let rows = (rect.top, rect.height);
        painter.out.round(edges, rows, radius, theme.chrome);
        let ghost = GhostButton {
            rect,
            radius: ITEM_RADIUS,
            surface: theme.chrome,
            hovered: is_hovered,
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.muted), ghost);
    }
}

/// Составляет тексты частей и ставит их по порядку мест.
fn shown_parts(parts: &[&StatusPart]) -> Vec<ShownPart> {
    let shown = parts.iter().map(|part| ShownPart {
        slot: part.slot,
        text: part.text.to_string(),
        has_dot: part.has_dot,
        is_clickable: part.is_clickable,
        is_open: part.is_open,
    });
    let mut shown: Vec<_> = shown.filter(|part| !part.text.is_empty()).collect();
    shown.sort_by_key(|part| part.slot);

    shown
}

/// Стоит ли место `slot` в ряду пунктов справа.
fn is_item(slot: StatusSlot) -> bool {
    match slot {
        StatusSlot::Selection
        | StatusSlot::Language
        | StatusSlot::Encoding
        | StatusSlot::TextLayout
        | StatusSlot::Viewer => true,
        StatusSlot::Path
        | StatusSlot::Errors
        | StatusSlot::Warnings
        | StatusSlot::Request
        | StatusSlot::UpdateMark
        | StatusSlot::Position => false,
    }
}

/// Ставит пункты справа налево между `min_left` и `right`; в узкой строке остаются те, которые
/// поместились. Без места курсора пункты стоят у самого края.
fn place_items(
    painter: &Painter,
    parts: &[ShownPart],
    (min_left, right): (f32, f32),
) -> Vec<ItemPlace> {
    let gap = painter.scaled(GAP);
    let mut right = match parts.iter().any(|part| part.slot == StatusSlot::Position) {
        true => right - gap,
        false => right,
    };
    let mut places = Vec::new();
    let items = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| is_item(part.slot));
    for (index, item) in items.rev() {
        let text_left = right - painter.width(Face::Caption, &item.text);
        let dot_room = match item.has_dot {
            true => painter.style.scale.size(DOT) as f32 + painter.scaled(DOT_GAP),
            false => 0.0,
        };
        let left = text_left - dot_room;
        if left < min_left {
            break;
        }
        places.push(ItemPlace {
            index,
            text: (text_left, right),
            left,
        });
        right = left - gap;
    }

    places
}

/// Ширина счётчика `count` вместе со значком.
fn counter_width(painter: &Painter, count: &str) -> f32 {
    painter.style.scale.icon(Size::S16)
        + painter.scaled(COUNTER_GAP)
        + painter.width(Face::Caption, count)
}

/// Ширина счётчиков замечаний вместе с промежутком после каждого.
fn counters_width(painter: &Painter, parts: &[ShownPart]) -> f32 {
    let is_counter = |slot| matches!(slot, StatusSlot::Errors | StatusSlot::Warnings);
    let widths = (parts.iter().filter(|part| is_counter(part.slot)))
        .map(|part| counter_width(painter, &part.text) + painter.scaled(GAP));

    widths.sum()
}

/// Проценты работы; у кольца без них - пусто.
fn percent_label(work: StatusWork) -> String {
    let percent = match work.look {
        WorkLook::Ring => work.percent,
        WorkLook::Download => Some(work.percent.unwrap_or(0).min(100)),
    };

    percent.map_or(String::new(), |percent| format!("{percent}%"))
}

/// Место процентов `label` вместе с промежутком перед ними.
fn percent_room(painter: &Painter, label: &str) -> f32 {
    match label {
        "" => 0.0,
        label => painter.scaled(PERCENT_GAP) + painter.width(Face::Small, label),
    }
}

/// Сколько места занимает ход работы с целой подписью.
fn work_width(painter: &Painter, work: StatusWork) -> f32 {
    let label = work.label;
    let run_width = |run: Run| painter.width(run.0, run.1);
    let percent = percent_label(work);
    let label_width = run_width((Face::Caption, label));

    match work.look {
        WorkLook::Ring => {
            let ring_room = painter.scaled(RING_ROOM + RING_GAP);

            ring_room + label_width + percent_room(painter, &percent)
        }
        WorkLook::Download => {
            painter.style.scale.icon(Size::S16)
                + label_width
                + painter.scaled(DOWNLOAD_BAR.0 + 3.0 * DOWNLOAD_GAP)
                + run_width((Face::Small, &percent))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        draw::{DEFAULT_STYLE, DrawList, Fonts, label_check::check_labels},
        text::Phrase,
    };

    const HEIGHT: usize = STATUS_BAR_HEIGHT as usize;

    fn parts() -> Vec<StatusPart> {
        let path = "src / очень / длинная / директория / файла / main.rs";
        let language = Phrase::LanguageIs {
            language: "Rust".into(),
            server: Some("rust-analyzer".into()),
        };
        let layout = Phrase::TextLayout {
            line_break: "LF".into(),
            has_tabs: false,
            size: 4,
        };
        let part = |slot, phrase: Phrase| StatusPart::new(slot, phrase);

        vec![
            part(
                StatusSlot::Position,
                Phrase::CaretAt {
                    line: 120,
                    column: 45,
                },
            ),
            part(StatusSlot::Path, Phrase::ShownPath(path.into())),
            part(StatusSlot::Errors, Phrase::Number(3)),
            part(StatusSlot::Warnings, Phrase::Number(12)),
            part(StatusSlot::Request, Phrase::UntouchedInRequest(128)),
            part(
                StatusSlot::UpdateMark,
                Phrase::VersionNumber("1.0.1".into()),
            )
            .clickable(),
            part(
                StatusSlot::Selection,
                Phrase::Selected {
                    chars: 12,
                    lines: 1,
                },
            ),
            StatusPart {
                has_dot: true,
                ..part(StatusSlot::Language, language).clickable()
            },
            part(StatusSlot::Encoding, Phrase::EncodingIs("UTF-8".into())).clickable(),
            part(StatusSlot::TextLayout, layout),
        ]
    }

    fn view(parts: &[StatusPart]) -> StatusBarView<'_> {
        StatusBarView {
            parts: parts.iter().collect(),
            notice: Some(StatusNotice {
                text: "Ошибка, о которой сказано подробно и поэтому длинно",
                tone: Tone::Error,
                is_clickable: true,
            }),
            work: Some(StatusWork {
                label: "Чтение проекта",
                look: WorkLook::Ring,
                percent: Some(40),
                spinner_frame: 0,
                can_stop: true,
            }),
        }
    }

    fn with_painter<R>(callback: impl FnOnce(&mut Painter) -> R) -> (DrawList, R) {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let result = callback(&mut Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        });

        (out, result)
    }

    /// Надписи строки шириной `width`; ни одна не вышла за своё место.
    fn texts(view: &StatusBarView, width: usize) -> Vec<String> {
        let (out, ()) = with_painter(|painter| {
            let area = crate::draw::PixelRect {
                left: 0,
                top: 0,
                width,
                height: HEIGHT,
            };
            painter.part(area, |painter| {
                let layout = StatusBarLayout::new(painter, view, (width, HEIGHT));
                layout.paint(painter, view, None);
            });
        });
        assert_eq!(check_labels([&out], (width, HEIGHT)), [], "{width}");

        out.texts().iter().map(|it| it.text.to_owned()).collect()
    }

    /// В тесной строке сначала укорачиваются левые части, потом пропадают пункты справа, а
    /// счётчики, ход работы и место курсора видны, пока им хватает и всей ширины.
    #[test]
    fn narrow_bar_drops_the_least_important() {
        let parts = parts();
        let download = StatusWork {
            look: WorkLook::Download,
            ..view(&parts).work.unwrap()
        };
        let with_download = StatusBarView {
            work: Some(download),
            ..view(&parts)
        };
        let mut item_counts = Vec::new();
        for width in (360..=1500).rev().step_by(20) {
            for view in [&view(&parts), &with_download] {
                let texts = texts(view, width);
                let has = |text: &str| texts.iter().any(|it| it == text);
                assert!(
                    has("3") && has("12") && has("40%") && has("120:45"),
                    "{width}: {texts:?}"
                );
            }
            let texts = texts(&view(&parts), width);
            let items = parts.iter().filter(|part| is_item(part.slot));
            let shown = items.filter(|item| texts.contains(&item.text.to_string()));
            item_counts.push(shown.count());
        }
        assert!(item_counts.is_sorted_by(|wide, narrow| wide >= narrow));
        assert!(item_counts[0] == 4 && *item_counts.last().unwrap() < 2);
        for width in [20, 60, 130, 200, 300] {
            texts(&view(&parts), width);
        }
    }

    #[test]
    fn parts_are_found_where_they_are_drawn() {
        let parts = parts();
        let view = view(&parts);
        let (_, layout) =
            with_painter(|painter| StatusBarLayout::new(painter, &view, (1500, HEIGHT)));
        for spot in [
            StatusSpot::Notice,
            StatusSpot::StopWork,
            StatusSpot::Part(StatusSlot::Language),
            StatusSpot::Part(StatusSlot::Encoding),
            StatusSpot::Part(StatusSlot::UpdateMark),
        ] {
            let rect = layout.rect(spot).unwrap();
            let middle = (
                f64::from(rect.left + rect.width / 2.0),
                f64::from(rect.top) + rect.height as f64 / 2.0,
            );
            assert_eq!(layout.under(middle), Some(spot));
        }
        let (work, stop) = (
            layout.rect(StatusSpot::Work).unwrap(),
            layout.rect(StatusSpot::StopWork).unwrap(),
        );
        assert_eq!(work.right(), stop.right(), "просвета до крестика нет");
        assert_eq!(
            layout.under((f64::from(stop.left) - 1.0, 12.0)),
            Some(StatusSpot::Work)
        );
        assert_eq!(layout.under((1.0, 12.0)), None);
    }
}
