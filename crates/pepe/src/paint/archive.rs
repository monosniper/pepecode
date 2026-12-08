//! Вкладка архива: карточка (значок, имя, сведения, кнопка распаковки) и таблица файлов
//! с шапкой "Имя / Размер".

use super::{
    Area, Canvas, Face, Icon, Notice, Painter, Rect, Size, Target, hits::Role, icons, row_height,
    size,
};

/// Поля карточки и таблицы от краёв просмотра (`space-4`), промежуток между ними (`space-3`).
const MARGIN: f32 = 16.0;
const BETWEEN: f32 = 12.0;
/// Карточка: поля, плашка значка, промежуток до подписей, скругление (`radius-lg`).
const CARD_PAD: f32 = 12.0;
const BADGE: f32 = 36.0;
const RADIUS: f32 = 10.0;
/// Кнопка распаковки: высота и поля.
const BUTTON: f32 = 28.0;
const BUTTON_PAD: f32 = 12.0;
/// Поля строк таблицы и промежуток значка и имени.
const CELL_PAD: f32 = 12.0;
const ICON_GAP: f32 = 6.0;

/// Что рисуется во вкладке архива.
pub struct ArchiveSheet<'a> {
    pub name: &'a str,
    pub summary: &'a str,
    pub button: &'a str,
    /// Идёт распаковка: кнопка отключена.
    pub busy: bool,
    /// Файлы: путь и подпись размера.
    pub entries: &'a [(String, String)],
    /// Прокрутка таблицы в строках.
    pub top: f64,
    /// Надпись на месте таблицы: список читается или не прочитан.
    pub notice: Option<&'a Notice>,
}

/// Высота карточки при масштабе `scale`.
fn card_height(scale: f32) -> usize {
    2 * size(CARD_PAD, scale) + size(BADGE, scale)
}

/// Верх строк таблицы: под карточкой и шапкой таблицы.
fn list_top(scale: f32) -> usize {
    size(MARGIN, scale) + card_height(scale) + size(BETWEEN, scale) + row_height(scale)
}

/// Сколько строк таблицы архива помещается в области `area`.
pub fn archive_rows(area: Area, scale: f32) -> usize {
    let room = area
        .height
        .saturating_sub(list_top(scale) + size(MARGIN, scale));

    room / row_height(scale)
}

impl Painter {
    /// Кнопка распаковки с подписью `label` в области шириной `width`: справа в карточке.
    fn unpack_place(&mut self, scale: f32, width: usize, label: &str) -> Rect {
        let wide = self.measure(Face::Body, label, scale) + 2.0 * BUTTON_PAD * scale;
        let right = width as f32 - (MARGIN + CARD_PAD) * scale;
        let tall = size(BUTTON, scale);
        let card = card_height(scale);

        Rect {
            left: right - wide,
            top: (size(MARGIN, scale) + (card - tall) / 2) as i32,
            width: wide,
            height: tall,
        }
    }

    /// Рисует вкладку архива `sheet` во всю область `canvas`.
    pub fn archive(&mut self, canvas: &mut Canvas, scale: f32, sheet: ArchiveSheet) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        canvas.fill(0.0, width as f32, 0, height, theme.background);
        // Вкладка архива закрывает текст: под ней ничего не нажимается.
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: width as f32,
            height,
        };
        self.hit(canvas, whole, Target::Nothing, Role::Area);
        let margin = MARGIN * scale;
        let (left, right) = (margin, width as f32 - margin);
        let ring = size(1.0, scale);
        let radius = RADIUS * scale;
        // Карточка: кольцо `strong`.
        let card = card_height(scale);
        let top = size(MARGIN, scale) as i32;
        let framed = |canvas: &mut Canvas, top: i32, tall: usize, color| {
            canvas.round((left, right), top, tall, radius, color);
            let inner = (left + ring as f32, right - ring as f32);
            let fill = theme.background;
            canvas.round(
                inner,
                top + ring as i32,
                tall - 2 * ring,
                radius - 1.0,
                fill,
            );
        };
        framed(canvas, top, card, theme.strong);
        let badge = size(BADGE, scale);
        let x = left + 16.0 * scale;
        let badge_top = top + size(CARD_PAD, scale) as i32;
        canvas.round(
            (x, x + badge as f32),
            badge_top,
            badge,
            6.0 * scale,
            theme.hover,
        );
        let icon = Size::S20.width(scale);
        let icon_top = Size::S20.top(badge_top, badge, scale);
        let at = x + (badge as f32 - icon) / 2.0;
        self.icons.draw(
            canvas,
            scale,
            Icon::Archive,
            Size::S20,
            (at, icon_top),
            theme.muted,
        );
        let x = x + badge as f32 + 12.0 * scale;
        let lines = Face::Strong.line(scale) + size(2.0, scale) + Face::Small.line(scale);
        let y = badge_top + (badge as i32 - lines as i32) / 2;
        self.write(canvas, scale, Face::Strong, sheet.name, (x, y), theme.text);
        let y = y + (Face::Strong.line(scale) + size(2.0, scale)) as i32;
        self.write(
            canvas,
            scale,
            Face::Small,
            sheet.summary,
            (x, y),
            theme.muted,
        );
        // Кнопка распаковки (`pc-btn-primary`): под указателем ярче.
        let button = self.unpack_place(scale, width, sheet.button);
        self.hit_off(canvas, button, Target::Unpack, Role::Button, sheet.busy);
        let fill = match self.hover == Target::Unpack {
            true => theme.primary_hover,
            false => theme.primary,
        };
        let edges = (button.left, button.right());
        canvas.round(edges, button.top, button.height, 6.0 * scale, fill);
        let y = Face::Body.centered(button.top, button.height, scale);
        let at = (button.left + BUTTON_PAD * scale, y);
        self.write(
            canvas,
            scale,
            Face::Body,
            sheet.button,
            at,
            theme.on_primary,
        );
        // Таблица: кольцо `hair`, шапка с чертой снизу.
        let table = top + (card + size(BETWEEN, scale)) as i32;
        let bottom = height as i32 - size(MARGIN, scale) as i32;
        if bottom <= table {
            return;
        }
        let tall = (bottom - table) as usize;
        framed(canvas, table, tall, theme.hair);
        let row = row_height(scale);
        let pad = CELL_PAD * scale;
        let head = Face::Label.centered(table, row, scale);
        self.write(
            canvas,
            scale,
            Face::Label,
            "Имя",
            (left + pad, head),
            theme.dim,
        );
        let wide = self.measure(Face::Label, "Размер", scale);
        let size_right = right - pad;
        let at = (size_right - wide, head);
        self.write(canvas, scale, Face::Label, "Размер", at, theme.dim);
        let rule = table + row as i32;
        canvas.fill(
            left + ring as f32,
            right - ring as f32,
            rule,
            ring,
            theme.hair,
        );
        let from = (rule + ring as i32).max(0) as usize;
        let rows = (bottom as usize).saturating_sub(from + ring);
        let mut part = canvas.part(left as usize + ring, from, (right - left) as usize, rows);
        if let Some(notice) = sheet.notice {
            self.notice(&mut part, scale, notice);
            return;
        }
        let pad = pad - ring as f32;
        let size_right = size_right - left - ring as f32;
        let (first, hidden) = super::rows_from(sheet.top, row);
        let count = (rows + hidden).div_ceil(row);
        for (index, (path, shown)) in sheet.entries.iter().enumerate().skip(first).take(count) {
            let y = ((index - first) * row) as i32 - hidden as i32;
            let (folder, name) = match path.rfind('/') {
                Some(at) => path.split_at(at + 1),
                None => ("", path.as_str()),
            };
            let sign = icons::file(name);
            let icon_top = Size::S16.top(y, row, scale);
            let color = self.file_color(name, theme.dim);
            self.icons
                .draw(&mut part, scale, sign, Size::S16, (pad, icon_top), color);
            let mut x = pad + Size::S16.width(scale) + ICON_GAP * scale;
            let text_top = Face::Body.centered(y, row, scale);
            x += self.write(
                &mut part,
                scale,
                Face::Body,
                folder,
                (x, text_top),
                theme.dim,
            );
            self.write(
                &mut part,
                scale,
                Face::Body,
                name,
                (x, text_top),
                theme.text,
            );
            let wide = self.measure(Face::Small, shown, scale);
            let small_top = Face::Small.centered(y, row, scale);
            let at = (size_right - wide, small_top);
            self.write(&mut part, scale, Face::Small, shown, at, theme.muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_card_is_drawn_and_its_button_is_hit() {
        let mut painter = Painter::new();
        let mut pixels = vec![0; 600 * 400];
        let mut canvas = crate::paint::tests::whole(&mut pixels, 600);
        let entries = [
            ("src/a.txt".to_owned(), "5 Б".to_owned()),
            ("b.txt".to_owned(), "2.0 КБ".to_owned()),
        ];
        let sheet = ArchiveSheet {
            name: "a.zip",
            summary: "ZIP · 2 файла",
            button: "Распаковать в папку a/",
            busy: false,
            entries: &entries,
            top: 0.0,
            notice: None,
        };
        painter.archive(&mut canvas, 1.0, sheet);
        assert!(pixels.iter().any(|&pixel| pixel != pixels[0]));
        let label = "Распаковать в папку a/";
        let Rect { left, top, .. } = painter.unpack_place(1.0, 600, label);
        // Кнопка - справа в карточке, посередине её высоты.
        assert!(left > 300.0 && top == 16 + (60 - 28) / 2);
        let inside = (f64::from(left) + 5.0, f64::from(top) + 5.0);
        let at = |point| painter.hits().at(point).map(|hit| hit.target);
        assert_eq!(at(inside), Some(Target::Unpack));
        // Мимо кнопки вкладка архива закрывает текст под ней.
        assert_eq!(at((1.0, 1.0)), Some(Target::Nothing));
        // Строки таблицы - под карточкой и шапкой, до нижнего поля.
        let area = Area {
            left: 0,
            top: 0,
            width: 600,
            height: 400,
        };
        assert_eq!(
            archive_rows(area, 1.0),
            (400 - (16 + 60 + 12 + 24) - 16) / 24
        );
    }
}
