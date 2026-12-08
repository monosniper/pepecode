//! Окна поиска посреди редактора: поиск файла по имени - строка запроса и список; поиск по
//! проекту - строка запроса, список найденного по файлам и предпросмотр файла выбранной
//! строки.

use super::{
    Area, Canvas, Face, FieldSpot, Layer, Painter, Rect, Target, Zone, draw_tinted,
    field::{Frame, Look},
    float::{FOOT, Lift},
    hits::Role,
    icons, labels, size,
};
use super::{Icon, Size};

/// Окно поиска файла при масштабе 1 (`pc-pal`): ширина, отступ сверху, верхняя строка, строка
/// запроса, отступ списка, строка списка и промежуток между строками, наибольшее число строк.
const FILES_WIDTH: f32 = 720.0;
const FILES_TOP: f32 = 16.0;
const NAME_ROW: f32 = 30.0;
const QUERY: f32 = 44.0;
const LIST_PAD: f32 = 4.0;
const TALL: f32 = 36.0;
const ROW_GAP: f32 = 1.0;
const FILES_ROWS: usize = 10;
/// Окно поиска по проекту при масштабе 1: наибольшие ширина и высота, поле от краёв области,
/// шапка, поле запроса и полоса вокруг него, ширина списка, строка списка, шапка
/// предпросмотра, колонка номеров строк.
const GREP_WIDTH: f32 = 1160.0;
const GREP_HEIGHT: f32 = 740.0;
const GREP_MARGIN: f32 = 12.0;
const HEAD: f32 = 36.0;
const FIELD: f32 = 32.0;
const FIELD_BAND: f32 = 44.0;
const LIST_WIDTH: f32 = 464.0;
const ROW: f32 = 24.0;
const PEEK_HEAD: f32 = 32.0;
const NUMBER: f32 = 36.0;

/// Строка списка поиска файла: имя, каталог и куски набранного в имени (символы).
pub struct FileRow<'a> {
    pub name: &'a str,
    pub dir: &'a str,
    pub pieces: &'a [(usize, usize)],
}

/// Окно поиска файла для отрисовки.
pub struct FilesView<'a, 'r> {
    pub input: super::Input<'a>,
    /// Строк в списке; строку по номеру даёт `row_at`, спрашиваются только видимые.
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> FileRow<'r>,
    /// Верх списка в строках, дробный: список едет плавно.
    pub top: f64,
    pub picked: usize,
    /// Надпись на месте пустого списка и сводка в подвале справа.
    pub empty: &'a str,
    pub total: &'a str,
}

/// Строка списка поиска по проекту.
pub enum GrepRow<'a> {
    /// Файл: имя, каталог и сколько в нём найдено.
    File {
        name: &'a str,
        dir: &'a str,
        count: usize,
    },
    /// Найденная строка: номер, текст, цвета подсветки (байты) и найденное (символы).
    Hit {
        line: usize,
        text: &'a str,
        colors: &'a [crate::syntax::Span],
        found: (usize, usize),
    },
}

/// Окно поиска по проекту для отрисовки.
pub struct GrepView<'a, 'r> {
    pub input: super::Input<'a>,
    /// Клавиши у поля запроса, а не у предпросмотра.
    pub focus: bool,
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> GrepRow<'r>,
    pub top: f64,
    pub picked: usize,
    /// Сводка справа в поле запроса ("13 совпадений · 7 файлов", "ищу…").
    pub status: &'a str,
    /// Надпись на месте пустого списка и близкое имя, которое можно искать вместо набранного.
    pub empty: &'a str,
    pub guess: Option<&'a str>,
    /// Подвал справа: найдено больше показанного.
    pub more: &'a str,
    /// Файл предпросмотра: каталог, имя и номер строки.
    pub place: Option<(&'a str, &'a str, usize)>,
}

/// Место окна поиска файла.
struct FilesFrame {
    rect: Rect,
    field: (f32, f32),
    list: i32,
    shown: usize,
    foot: Rect,
}

/// Место окна поиска по проекту.
struct GrepFrame {
    rect: Rect,
    field: Rect,
    /// Левый край и ширина текста поля.
    text: (f32, f32),
    list: Rect,
    rows: usize,
    peek_head: Rect,
    peek: Rect,
    foot: Rect,
}

impl Painter {
    /// Место окна поиска файла со списком из `count` строк в редакторе `area`.
    fn files_frame(&mut self, scale: f32, area: Area, count: usize) -> FilesFrame {
        let pitch = size(TALL + ROW_GAP, scale);
        let top = size(FILES_TOP, scale) as i32;
        let fixed = size(NAME_ROW, scale) + size(QUERY, scale) + 2 * size(LIST_PAD, scale);
        let foot = size(FOOT, scale);
        let room = area.height.saturating_sub(fixed + foot + 2 * top as usize);
        let most = (room / pitch).clamp(1, FILES_ROWS);
        let shown = count.clamp(1, most);
        let width = (FILES_WIDTH * scale).min(area.width.saturating_sub(2 * top as usize) as f32);
        let height = fixed + shown * pitch + foot;
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        let query = top + size(NAME_ROW, scale) as i32;
        let field_left = left + 40.0 * scale;
        let field = (
            field_left,
            (rect.right() - 16.0 * scale - field_left).max(0.0),
        );
        let list = query + (size(QUERY, scale) + size(LIST_PAD, scale)) as i32;

        FilesFrame {
            rect,
            field,
            list,
            shown,
            foot: Rect {
                top: top + (height - foot) as i32,
                height: foot,
                ..rect
            },
        }
    }

    /// Место окна поиска по проекту в редакторе `area`.
    fn grep_frame(&mut self, scale: f32, area: Area) -> GrepFrame {
        let margin = size(GREP_MARGIN, scale);
        let width = (GREP_WIDTH * scale).min(area.width.saturating_sub(2 * margin) as f32);
        let height = size(GREP_HEIGHT, scale).min(area.height.saturating_sub(2 * margin));
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let top = ((area.height as i32 - height as i32) / 2).max(0);
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        let pad = 12.0 * scale;
        let field_top = top + size(HEAD, scale) as i32;
        let field = Rect {
            left: left + pad,
            top: field_top,
            width: width - 2.0 * pad,
            height: size(FIELD, scale),
        };
        let status = self.measure(Face::Small, "99 999 совпадений · 9 999 файлов", scale);
        let text_left = field.left + 32.0 * scale;
        let text = (
            text_left,
            (field.right() - status - 20.0 * scale - text_left).max(0.0),
        );
        let body = field_top + size(FIELD_BAND, scale) as i32;
        let foot = size(FOOT, scale);
        let bottom = top + (height - foot) as i32;
        let body_height = (bottom - body).max(0) as usize;
        // На узком окне список - две пятых ширины.
        let list_width = (LIST_WIDTH * scale).min(width * 0.4).max(0.0);
        let list = Rect {
            left,
            top: body,
            width: list_width,
            height: body_height,
        };
        let pad = size(LIST_PAD, scale);
        let rows = (body_height.saturating_sub(2 * pad) / size(ROW, scale)).max(1);
        let peek_left = left + list_width;
        let head = size(PEEK_HEAD, scale).min(body_height);
        let peek_head = Rect {
            left: peek_left,
            top: body,
            width: rect.right() - peek_left,
            height: head,
        };
        let peek = Rect {
            top: body + head as i32,
            height: body_height - head,
            ..peek_head
        };

        GrepFrame {
            rect,
            field,
            text,
            list,
            rows,
            peek_head,
            peek,
            foot: Rect {
                top: bottom,
                height: foot,
                ..rect
            },
        }
    }

    /// Сколько строк списка видно в окне: поиска файла (`compact`, со списком из `count`
    /// строк) или поиска по проекту.
    pub fn finder_page(
        &mut self,
        scale: f32,
        area: Area,
        (compact, count): (bool, usize),
    ) -> usize {
        match compact {
            true => self.files_frame(scale, area, FILES_ROWS.max(count)).shown,
            false => self.grep_frame(scale, area).rows,
        }
    }

    /// Поле запроса окна поиска файла (`compact`, со списком из `count` строк) или поиска по
    /// проекту в редакторе `area`.
    fn finder_field(
        &mut self,
        scale: f32,
        (area, compact, count): (Area, bool, usize),
    ) -> FieldSpot {
        match compact {
            true => {
                let frame = self.files_frame(scale, area, count);
                FieldSpot {
                    rect: Rect {
                        top: frame.rect.top + size(NAME_ROW, scale) as i32,
                        height: size(QUERY, scale),
                        ..frame.rect
                    },
                    text: frame.field,
                    face: Face::Query,
                    frame: None,
                }
            }
            false => {
                let frame = self.grep_frame(scale, area);
                FieldSpot {
                    rect: frame.field,
                    text: frame.text,
                    face: Face::Plain,
                    frame: Some(Frame {
                        radius: 6.0,
                        under: self.theme.raised,
                    }),
                }
            }
        }
    }

    /// Область текста предпросмотра окна поиска по проекту в редакторе `area` (от его левого
    /// верхнего угла). `None` - места под предпросмотр нет.
    pub fn peek_area(&mut self, scale: f32, area: Area) -> Option<Area> {
        let peek = self.grep_frame(scale, area).peek;

        (peek.height >= super::line_height(scale) && peek.width >= 1.0).then(|| Area {
            left: peek.left as usize,
            top: peek.top.max(0) as usize,
            width: peek.width as usize,
            height: peek.height,
        })
    }

    /// Рисует окно поиска файла `view`.
    pub fn files(&mut self, canvas: &mut Canvas, scale: f32, view: FilesView) {
        let theme = self.theme;
        let frame = self.files_frame(scale, canvas.area, view.count);
        let rect = frame.rect;
        let canvas = &mut canvas.above(Layer::Modal);
        self.float(canvas, scale, rect, Lift::High);
        // Верхняя строка: название окна и его клавиша.
        let pad = 6.0 * scale;
        let name_top = rect.top + pad as i32;
        let name_row = size(NAME_ROW, scale) - pad as usize;
        let x = rect.left + pad + 8.0 * scale;
        let top = Face::Label.centered(name_top, name_row, scale);
        let wrote = self.write(
            canvas,
            scale,
            Face::Label,
            "Найти файл",
            (x, top),
            theme.text,
        );
        let at = x + wrote + 10.0 * scale;
        self.kbd(
            canvas,
            scale,
            "Ctrl+Shift+N",
            (at, name_top, name_row),
            None,
        );
        // Строка запроса: значок, поле, черта под ней.
        let query = rect.top + size(NAME_ROW, scale) as i32;
        let height = size(QUERY, scale);
        let icon_top = Size::S16.top(query, height, scale);
        let icon = rect.left + 16.0 * scale;
        self.icons.draw(
            canvas,
            scale,
            Icon::Search,
            Size::S16,
            (icon, icon_top),
            theme.dim,
        );
        let spot = self.finder_field(scale, (canvas.area, true, view.count));
        let look = Look {
            id: 0,
            focus: true,
            error: false,
        };
        self.input_field(canvas, scale, spot, view.input, look);
        let ring = size(1.0, scale);
        let rule = query + (height - ring) as i32;
        canvas.fill(rect.left, rect.right(), rule, ring, self.raised_hair());
        // Список.
        let pitch = size(TALL + ROW_GAP, scale);
        let tall = size(TALL, scale);
        let sides = (rect.left + 4.0 * scale, rect.right() - 4.0 * scale);
        if view.count == 0 {
            let width = self.measure(Face::Body, view.empty, scale);
            let at = (
                rect.left + (rect.width - width) / 2.0,
                Face::Body.centered(frame.list, tall, scale),
            );
            self.write(canvas, scale, Face::Body, view.empty, at, theme.dim);
        }
        let (first, hidden) = super::rows_from(view.top, pitch);
        let mut part = canvas.part(
            0,
            frame.list.max(0) as usize,
            canvas.area.width,
            frame.shown * pitch,
        );
        let list = &mut part;
        let rows = first.min(view.count)..(first + frame.shown + 1).min(view.count);
        for (place, index) in rows.enumerate() {
            let row = (view.row_at)(index);
            let y = (place * pitch) as i32 - hidden as i32;
            let line = Rect {
                top: y,
                height: pitch,
                ..rect
            };
            self.hit(list, line, Target::Line(index), Role::Item);
            let picked = index == view.picked;
            let fill = match (picked, self.hover == Target::Line(index)) {
                (true, _) => Some(self.raised_picked()),
                (false, true) => Some(self.raised_hover()),
                _ => None,
            };
            if let Some(fill) = fill {
                list.round(sides, y, tall, 6.0 * scale, fill);
            }
            let faint = if picked { theme.muted } else { theme.dim };
            let x = sides.0 + 8.0 * scale;
            let sign = icons::file(row.name);
            let sign_top = Size::S16.top(y, tall, scale);
            let width = Size::S16.width(scale);
            self.icons.draw(
                list,
                scale,
                sign,
                Size::S16,
                (x + (16.0 * scale - width) / 2.0, sign_top),
                self.file_color(row.name, faint),
            );
            let x = x + 24.0 * scale;
            let top = Face::Plain.centered(y, tall, scale);
            let room = sides.1 - 8.0 * scale - x;
            let name = self.fit(Face::Plain, row.name, room, scale);
            let wrote = self.write(list, scale, Face::Plain, &*name, (x, top), theme.text);
            let marks: Vec<usize> = (row.pieces.iter())
                .flat_map(|&(from, to)| from..to)
                .collect();
            self.underline(list, scale, Face::Plain, (&name, &marks), (x, top));
            let from = x + wrote + 8.0 * scale;
            let dir = self.fit_start(Face::Small, row.dir, sides.1 - 8.0 * scale - from, scale);
            let top = Face::Small.centered(y, tall, scale);
            self.write(list, scale, Face::Small, &*dir, (from, top), faint);
        }
        self.list_foot(
            canvas,
            scale,
            frame.foot,
            &[("Enter", "открыть"), ("Shift+Enter", "в соседней панели")],
            view.total,
        );
    }

    /// Затемняет всё окно `whole`, кроме окна поиска по проекту в редакторе `pane` (области
    /// внутри `whole`); рисуется после всех частей окна.
    pub fn grep_scrim(&mut self, whole: &mut Canvas, scale: f32, pane: Area) {
        let mut rect = self.grep_frame(scale, pane).rect;
        rect.left += pane.left as f32 - whole.area.left as f32;
        rect.top += pane.top as i32 - whole.area.top as i32;
        self.scrim(whole, scale, Some((rect, Lift::High)));
    }

    /// Рисует окно поиска по проекту `view`; предпросмотр рисует `peek`, затемнение -
    /// `grep_scrim`.
    pub fn grep(&mut self, canvas: &mut Canvas, scale: f32, view: GrepView) {
        let theme = self.theme;
        let frame = self.grep_frame(scale, canvas.area);
        let rect = frame.rect;
        let canvas = &mut canvas.above(Layer::Modal);
        // Затемнённый редактор вокруг окна не наводится; нажатие мимо окна закрывает его и
        // срабатывает как обычное.
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: canvas.area.width as f32,
            height: canvas.area.height,
        };
        self.hit(canvas, whole, Target::Nothing, Role::Area);
        self.float(canvas, scale, rect, Lift::High);
        // Шапка: название и клавиша.
        let head = size(HEAD, scale);
        let x = rect.left + 16.0 * scale;
        let top = Face::Title.centered(rect.top, head, scale);
        let title = "Поиск по проекту";
        let wrote = self.write(canvas, scale, Face::Title, title, (x, top), theme.text);
        self.kbd(
            canvas,
            scale,
            "Ctrl+Shift+F",
            (x + wrote + 8.0 * scale, rect.top, head),
            None,
        );
        let spot = self.finder_field(scale, (canvas.area, false, view.count));
        let look = Look {
            id: 0,
            focus: view.focus,
            error: false,
        };
        self.input_field(canvas, scale, spot, view.input, look);
        let field = spot.rect;
        let ring = size(1.0, scale);
        let icon_top = Size::S16.top(field.top, field.height, scale);
        self.icons.draw(
            canvas,
            scale,
            Icon::Search,
            Size::S16,
            (field.left + 8.0 * scale, icon_top),
            theme.dim,
        );
        let status_width = self.measure(Face::Small, view.status, scale);
        let at = field.right() - 10.0 * scale - status_width;
        let top = Face::Small.centered(field.top, field.height, scale);
        self.write(
            canvas,
            scale,
            Face::Small,
            view.status,
            (at, top),
            theme.dim,
        );
        // Тело: черта сверху, список слева, предпросмотр справа.
        let list = frame.list;
        let hair = self.raised_hair();
        canvas.fill(rect.left, rect.right(), list.top, ring, hair);
        let peek_left = frame.peek_head.left;
        canvas.fill(
            peek_left,
            peek_left + ring as f32,
            list.top,
            list.height,
            hair,
        );
        let inset = theme.inset;
        let head = frame.peek_head;
        canvas.fill(
            head.left + ring as f32,
            head.right(),
            head.top + ring as i32,
            head.height,
            inset,
        );
        canvas.fill(
            head.left + ring as f32,
            head.right(),
            head.top + (head.height - ring) as i32,
            ring,
            hair,
        );
        if let Some((dir, name, line)) = view.place {
            let x = head.left + 12.0 * scale;
            let top = Face::Mono.centered(head.top, head.height, scale);
            let mut x = x + self.write(canvas, scale, Face::Mono, dir, (x, top), theme.dim);
            x += self.write(canvas, scale, Face::Mono, name, (x, top), theme.text) + 4.0 * scale;
            let line = format!(":{line}");
            let top = Face::Small.centered(head.top, head.height, scale);
            self.write(canvas, scale, Face::Small, &line, (x, top), theme.dim);
            let note = "правки сохраняются в файл";
            let width = self.measure(Face::Caption, note, scale);
            let top = Face::Caption.centered(head.top, head.height, scale);
            let at = (head.right() - 12.0 * scale - width, top);
            self.write(canvas, scale, Face::Caption, note, at, theme.dim);
        }
        let row = size(ROW, scale);
        let pad = size(LIST_PAD, scale);
        let sides = (list.left + pad as f32, list.right() - pad as f32);
        if view.count == 0 {
            self.grep_empty(
                canvas,
                scale,
                (sides, list.top + pad as i32),
                (view.empty, view.guess),
            );
        }
        let (first, hidden) = super::rows_from(view.top, row);
        let mut part = canvas.part(
            0,
            (list.top + pad as i32).max(0) as usize,
            canvas.area.width,
            frame.rows * row,
        );
        let canvas_list = &mut part;
        let rows = first.min(view.count)..(first + frame.rows + 1).min(view.count);
        for (place, index) in rows.enumerate() {
            let y = (place * row) as i32 - hidden as i32;
            let line = Rect {
                top: y,
                height: row,
                ..list
            };
            self.hit(canvas_list, line, Target::Line(index), Role::Item);
            let picked = index == view.picked;
            let fill = match (picked, self.hover == Target::Line(index)) {
                (true, _) => Some(self.raised_picked()),
                (false, true) => Some(self.raised_hover()),
                _ => None,
            };
            if let Some(fill) = fill {
                canvas_list.round(sides, y, row, 4.0 * scale, fill);
            }
            let faint = if picked { theme.muted } else { theme.dim };
            match (view.row_at)(index) {
                GrepRow::File { name, dir, count } => {
                    let x = sides.0 + 28.0 * scale;
                    let sign = icons::file(name);
                    let sign_top = Size::S16.top(y, row, scale);
                    let width = Size::S16.width(scale);
                    self.icons.draw(
                        canvas_list,
                        scale,
                        sign,
                        Size::S16,
                        (x - 4.0 * scale - width, sign_top),
                        self.file_color(name, faint),
                    );
                    let count = count.to_string();
                    let count_width = self.measure(Face::Small, &count, scale);
                    let count_at = sides.1 - 8.0 * scale - count_width;
                    let small = Face::Small.centered(y, row, scale);
                    self.write(
                        canvas_list,
                        scale,
                        Face::Small,
                        &count,
                        (count_at, small),
                        faint,
                    );
                    let top = Face::Strong.centered(y, row, scale);
                    let room = count_at - 8.0 * scale - x;
                    let name = self.fit(Face::Strong, name, room, scale);
                    let wrote = self.write(
                        canvas_list,
                        scale,
                        Face::Strong,
                        &*name,
                        (x, top),
                        theme.text,
                    );
                    let from = x + wrote + 8.0 * scale;
                    let dir =
                        self.fit_start(Face::Small, dir, count_at - 8.0 * scale - from, scale);
                    self.write(canvas_list, scale, Face::Small, &*dir, (from, small), faint);
                }
                GrepRow::Hit {
                    line,
                    text,
                    colors,
                    found,
                } => {
                    let number = (line + 1).to_string();
                    let width = self.measure(Face::Small, &number, scale);
                    let column = sides.0 + 4.0 * scale + NUMBER * scale;
                    let small = Face::Small.centered(y, row, scale);
                    let at = (column - 12.0 * scale - width, small);
                    self.write(canvas_list, scale, Face::Small, &number, at, faint);
                    let room = sides.1 - 8.0 * scale - column;
                    let mut clip =
                        canvas_list.part(0, 0, (sides.1 - 8.0 * scale) as usize, usize::MAX);
                    let top = Face::Mono.centered(y, row, scale);
                    self.grep_code(&mut clip, scale, (text, colors, found), (column, top), room);
                }
            }
        }
        let aside = view.more;
        self.list_foot(
            canvas,
            scale,
            frame.foot,
            &[("Enter", "открыть"), ("Shift+Enter", "в соседней панели")],
            aside,
        );
    }

    /// Строка кода `text` найденного: участки подсветки `colors` (байты), найденное `found`
    /// (символы) на подложке; найденное правее края сдвигает строку влево.
    fn grep_code(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (text, colors, found): (&str, &[crate::syntax::Span], (usize, usize)),
        (x, top): (f32, i32),
        room: f32,
    ) {
        let theme = self.theme;
        let cell = self.measure(Face::Mono, "0", scale).max(1.0);
        let fits = (room / cell).max(0.0) as usize;
        let skip = skip(found, fits);
        let shown: String = text.chars().skip(skip).take(fits + 1).collect();
        let (from, to) = (
            found.0.saturating_sub(skip),
            found.1.saturating_sub(skip).min(fits),
        );
        if to > from {
            let line = Face::Mono.line(scale);
            let (from, to) = (x + from as f32 * cell, x + to as f32 * cell);
            canvas.round((from, to), top, line, 2.0 * scale, theme.found);
        }
        let base = crate::fuzzy::byte(text, skip);
        let laid = labels::label(&mut self.labels, &mut self.fonts, Face::Mono, &shown, scale);
        let tint = Some((colors, base, &theme));
        draw_tinted(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            (x, top),
            theme.text,
            tint,
        );
    }

    /// Пустой список поиска по проекту: надпись, а при близком имени - подсказка искать его.
    fn grep_empty(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        ((left, right), top): ((f32, f32), i32),
        (empty, guess): (&str, Option<&str>),
    ) {
        let theme = self.theme;
        let Some(guess) = guess else {
            let row = size(ROW, scale);
            let at = (left + 8.0 * scale, Face::Caption.centered(top, row, scale));
            self.write(canvas, scale, Face::Caption, empty, at, theme.dim);
            return;
        };
        // Подсказка (`pc-pal-hint`): значок, текст, близкое имя и действие.
        let height = size(32.0, scale);
        let place = Rect {
            left,
            top,
            width: right - left,
            height,
        };
        self.hit(canvas, place, Target::Line(0), Role::Item);
        let fill = match self.hover == Target::Line(0) {
            true => self.raised_active(),
            false => self.raised_hover(),
        };
        canvas.round((left, right), top, height, 6.0 * scale, fill);
        let x = left + 12.0 * scale;
        let icon_top = Size::S16.top(top, height, scale);
        self.icons.draw(
            canvas,
            scale,
            Icon::Info,
            Size::S16,
            (x, icon_top),
            theme.dim,
        );
        let caption = Face::Caption.centered(top, height, scale);
        let x = x + 24.0 * scale;
        let x = x + self.write(
            canvas,
            scale,
            Face::Caption,
            "ничего не найдено, похоже на ",
            (x, caption),
            theme.muted,
        );
        let mono = Face::Mono.centered(top, height, scale);
        self.write(canvas, scale, Face::Mono, guess, (x, mono), theme.text);
        let action = "искать его";
        let width = self.measure(Face::Caption, action, scale)
            + self.kbd_width("Enter", scale)
            + 6.0 * scale;
        let at = right - 12.0 * scale - width;
        let wrote = self.kbd(canvas, scale, "Enter", (at, top, height), None);
        let at = at + wrote + 6.0 * scale;
        self.write(
            canvas,
            scale,
            Face::Caption,
            action,
            (at, caption),
            theme.text,
        );
    }

    /// Рисует в области предпросмотра редактор `editor`: тот же текст, номера строк и курсор
    /// (`caret`), что в основном редакторе.
    pub fn peek(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (editor, decor): (&pepe_core::Editor, &super::Decor),
        caret: bool,
    ) {
        let Some(Area {
            left,
            top,
            width,
            height,
        }) = self.peek_area(scale, canvas.area)
        else {
            return;
        };
        let background = self.theme.background;
        // Нижние углы предпросмотра - углы окна.
        let mut above = canvas.above(Layer::Modal);
        let mut part = above.part(left, top, width, height);
        part.fill(0.0, width as f32, 0, height, background);
        self.zone(&part, Zone::Pane, Role::Text);
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: width as f32,
            height,
        };
        self.hit(&part, whole, Target::Peek, Role::Text);
        self.swap_peek();
        self.mute = true;
        self.text(&mut part, scale, editor, decor, caret);
        self.mute = false;
        self.swap_peek();
    }

    /// Меняет местами разложенные строки основного редактора и предпросмотра.
    fn swap_peek(&mut self) {
        std::mem::swap(&mut self.rows, &mut self.peek_rows.0);
        std::mem::swap(&mut self.rows_for, &mut self.peek_rows.1);
    }

    /// Место и символ в тексте предпросмотра под точкой `x`, `y` его области высотой `height`.
    pub fn peek_locate(
        &mut self,
        (x, y): (f64, f64),
        height: usize,
        scale: f32,
        editor: &pepe_core::Editor,
    ) -> (Option<pepe_core::Cursor>, Option<pepe_core::Cursor>) {
        self.swap_peek();
        let found = (
            self.locate(x, y, height, scale, editor),
            self.cell(x, y, height, scale, editor),
        );
        self.swap_peek();

        found
    }
}

/// Сколько символов строки пропустить слева, чтобы найденное `found` поместилось в `room`
/// ячеек вместе с десятком символов после него; начало найденного не пропускается.
pub(super) fn skip(found: (usize, usize), room: usize) -> usize {
    if found.1 <= room {
        return 0;
    }

    (found.1 + 10).saturating_sub(room).min(found.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_rows_follow_the_fractional_scroll_and_the_window_covers_the_editor() {
        let mut painter = Painter::new();
        let (width, height) = (1300, 800);
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let mut pixels = vec![0; width * height];
        let input = super::super::Input {
            text: "",
            caret: Some(0),
            selection: None,
        };
        let row = |_| GrepRow::File {
            name: "a.rs",
            dir: "src",
            count: 1,
        };
        let mut grep = |painter: &mut Painter, top| {
            let view = GrepView {
                input,
                focus: true,
                count: 100,
                row_at: &row,
                top,
                picked: 0,
                status: "",
                empty: "",
                guess: None,
                more: "",
                place: None,
            };
            painter.begin();
            let mut canvas = Canvas::new(&mut pixels, width, area);
            painter.zone(&canvas, Zone::Pane, Role::Text);
            painter.grep(&mut canvas, 1.0, view);
        };
        let frame = painter.grep_frame(1.0, area);
        let line = ROW as f64;
        let list = f64::from(frame.list.top) + f64::from(LIST_PAD);
        let x = f64::from(frame.list.left) + 50.0;
        let at =
            |painter: &Painter, (x, y): (f64, f64)| painter.hits().at((x, y)).map(|hit| hit.target);
        grep(&mut painter, 0.0);
        assert_eq!(at(&painter, (x, list + 0.5 * line)), Some(Target::Line(0)));
        assert_eq!(at(&painter, (x, list + 1.5 * line)), Some(Target::Line(1)));
        // Шапка - поверхность окна; мимо окна затемнённый редактор не наводится, но остаётся
        // частью окна под указателем.
        let head = (x, f64::from(frame.rect.top) + 5.0);
        assert_eq!(at(&painter, head), Some(Target::Zone(Zone::Float)));
        assert_eq!(at(&painter, (1.0, list)), Some(Target::Nothing));
        assert_eq!(painter.hits().zone((1.0, list)), Some(Zone::Pane));
        // Прокрутка на 2.5 строки: под той же точкой - строка на 2.5 ниже.
        grep(&mut painter, 2.5);
        assert_eq!(at(&painter, (x, list + 0.6 * line)), Some(Target::Line(3)));
        assert_eq!(
            painter.hits().at((x, list)).map(|hit| hit.layer),
            Some(Layer::Modal)
        );
        // Окно поиска файла: строки по 36 с промежутком 1.
        let file = |_| FileRow {
            name: "a.rs",
            dir: "src",
            pieces: &[],
        };
        let view = FilesView {
            input,
            count: 3,
            row_at: &file,
            top: 0.0,
            picked: 0,
            empty: "",
            total: "",
        };
        painter.begin();
        painter.files(&mut Canvas::new(&mut pixels, width, area), 1.0, view);
        let files = painter.files_frame(1.0, area, 3);
        assert_eq!(files.shown, 3);
        let y = f64::from(files.list) + 37.0 * 1.5;
        let x = f64::from(files.rect.left) + 50.0;
        assert_eq!(at(&painter, (x, y)), Some(Target::Line(1)));
    }

    #[test]
    fn far_match_shifts_the_line_into_view() {
        assert_eq!(skip((5, 10), 80), 0);
        assert_eq!(skip((100, 110), 80), 40);
        // Найденное длиннее места: видно его начало.
        assert_eq!(skip((100, 300), 80), 100);
        assert_eq!(crate::fuzzy::byte("аб", 1), 2);
    }
}
