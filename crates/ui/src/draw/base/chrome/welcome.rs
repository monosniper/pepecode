//! Стартовый экран по доске "Стартовый экран": колонка 680 посередине области редактора -
//! знак и имя, кнопка "Открыть папку" и недавние проекты строками 52. Пустой редактор проекта
//! по доске EmptyEditor: приглушённый знак и сочетания.

use crate::keys::Act;
use std::path::PathBuf;

use crate::draw::base::{
    Face, Painter, Rect,
    kit::{
        Area, Canvas, EmptyItem, Fill, Ghost, Icon, ListRow, ListSurface, Mark, ROW_BUTTON_ROOM,
        Role, Solid, Target, Tip, WelcomeSpot, blend,
    },
    size,
};
use crate::text::{Phrase, Text, t};

/// Размеры доски при масштабе 1: колонка 680 с полями 24, отступ сверху 48, знак 88, кнопка
/// 32 через 116 от верха, заголовок списка через 184, строки 52 через 218 (поиска проекта
/// нет), поле снизу 24.
pub(crate) const COLUMN: f32 = 680.0;
pub(crate) const SIDE: f32 = 24.0;
pub(crate) const TOP: f32 = 48.0;
pub(crate) const LOGO: f32 = 88.0;
pub(crate) const BUTTON_TOP: f32 = 116.0;
pub(crate) const BUTTON: f32 = 32.0;
pub(crate) const HEADING_TOP: f32 = 184.0;
pub(crate) const ROWS_TOP: f32 = 218.0;
pub(crate) const ROW: f32 = 52.0;
pub(crate) const BOTTOM: f32 = 24.0;
pub(crate) const OPEN: &str = t(Text::OpenFolder);
pub(crate) const OPEN_KEY: Act = Act::ProjectOpen;
/// Подсказка крестика недавнего проекта.
pub(in crate::draw::base) const FORGET_TIP: Tip = Tip::Button {
    name: t(Text::ForgetRecent),
    act: Some(Act::RecentForget),
};

/// Пустой редактор при масштабе 1: знак 56, промежутки между знаком, заголовком и сочетаниями
/// 16, строки сочетаний 18 через 8, колонки через 24.
pub(crate) const QUIET_LOGO: f32 = 56.0;
pub(crate) const EMPTY_GAP: f32 = 16.0;
pub(crate) const KEY_ROW: f32 = 18.0;
pub(crate) const KEY_ROW_GAP: f32 = 8.0;
pub(crate) const KEY_COLUMN_GAP: f32 = 24.0;
/// Сочетания пустого редактора по порядку: пункт, подпись и клавиши.
pub(crate) const EMPTY_KEYS: [(EmptyItem, &str, Act); 2] = [
    (EmptyItem::File, t(Text::FindFile), Act::FindFile),
    (EmptyItem::Grep, t(Text::ProjectSearch), Act::FindProject),
];

/// Левый край текста колонки и верх экрана в области шириной `width`.
pub(crate) fn origin(width: usize, scale: f32) -> (f32, f32) {
    let column = (COLUMN * scale).min(width as f32);

    ((width as f32 - column) / 2.0 + SIDE * scale, TOP * scale)
}

/// Сколько недавних проектов помещается в области высотой `height`.
pub fn welcome_fit(height: usize, scale: f32) -> usize {
    let room = height as f32 - (TOP + ROWS_TOP + BOTTOM) * scale;

    (room / (ROW * scale)).max(0.0) as usize
}

impl Painter {
    /// Рисует значок приложения стороной `side` с левым верхним углом `at`; `quiet` -
    /// серым и на треть видимым, как в макете.
    fn logo(&mut self, canvas: &mut Canvas, side: usize, (left, top): (f32, f32), quiet: bool) {
        let stale = (self.logo_scaled.as_ref()).is_none_or(|(known, _)| *known != side);
        if let Some(picture) = self.favicon.as_ref().filter(|_| stale) {
            self.logo_scaled = Some((side, crate::picture::shrink(picture, (side, side))));
        }
        let Some((_, pixels)) = &self.logo_scaled else {
            return;
        };
        for (y, source) in pixels.chunks_exact(side).enumerate() {
            let row = canvas.row(top as usize + y);
            for (column, &pixel) in source.iter().enumerate() {
                let Some(target) = row.get_mut(left as usize + column) else {
                    continue;
                };
                let (mut color, mut alpha) = (pixel & 0xff_ffff, pixel >> 24);
                if quiet {
                    let channel = |shift: u32| (color >> shift) & 0xff;
                    // Как в макете: `filter: grayscale(1); opacity: .35`.
                    let gray = (channel(16) * 2126 + channel(8) * 7152 + channel(0) * 722) / 10_000;
                    (color, alpha) = (gray * 0x01_0101, alpha * 35 / 100);
                }
                *target = blend(*target, color, alpha);
            }
        }
    }

    /// Рисует пустой редактор проекта посередине области: приглушённый знак, "Нет открытых
    /// файлов" и сочетания действий из `EMPTY_KEYS` - кнопками `Target::Empty`.
    /// В карте попаданий: сочетания - `Target::Empty` (`Button`), знак - `Target::Logo` (`Glance`).
    pub fn empty_editor(&mut self, canvas: &mut Canvas, scale: f32) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let gap = EMPTY_GAP * scale;
        let (row, row_gap) = (size(KEY_ROW, scale), KEY_ROW_GAP * scale);
        let side = size(QUIET_LOGO, scale);
        let title = t(Text::NoOpenFiles);
        let title_height = Face::Title.line(scale) as f32;
        let keys_height = EMPTY_KEYS.len() as f32 * (row as f32 + row_gap) - row_gap;
        let total = side as f32 + gap + title_height + gap + keys_height;
        let mut y = ((height as f32 - total) / 2.0).max(0.0);
        let center = width as f32 / 2.0;
        let at = (center - side as f32 / 2.0, y);
        let place = Rect {
            left: at.0,
            top: at.1 as i32,
            width: side as f32,
            height: side,
        };
        // Значок не нажимается: место в карте только ради цвета под указателем.
        self.hit(canvas, place, Target::Logo, Role::Glance);
        let quiet = self.hover != Target::Logo;
        self.logo(canvas, side, at, quiet);
        y += side as f32 + gap;
        let title_left = center - self.measure(Face::Title, title, scale) / 2.0;
        self.write(
            canvas,
            scale,
            Face::Title,
            title,
            (title_left, y as i32),
            theme.text,
        );
        y += title_height + gap;
        let label_width = (EMPTY_KEYS.iter())
            .map(|(_, label, _)| self.measure(Face::Body, label, scale))
            .fold(0.0, f32::max);
        let key_width = (EMPTY_KEYS.iter())
            .map(|&(_, _, key)| self.kbd_width(key, scale))
            .fold(0.0, f32::max);
        let left = center - (label_width + KEY_COLUMN_GAP * scale + key_width) / 2.0;
        let right = left + label_width + KEY_COLUMN_GAP * scale + key_width;
        let pad = KEY_ROW_GAP * scale / 2.0;
        for (item, label, key) in EMPTY_KEYS {
            let top = y as i32;
            let ghost = Ghost {
                rect: Rect {
                    left: left - 2.0 * pad,
                    top: top - pad as i32,
                    width: right - left + 4.0 * pad,
                    height: row + 2 * pad as usize,
                },
                radius: 4.0,
                surface: theme.background,
                target: Target::Empty(item),
                role: Role::Button,
                disabled: false,
            };
            let color = self.ghost(canvas, scale, ghost, false, theme.muted);
            let at = (left, Face::Body.centered(top, row, scale));
            self.write(canvas, scale, Face::Body, label, at, color);
            let key_left = right - self.kbd_width(key, scale);
            self.kbd(canvas, scale, key, (key_left, top, row), None);
            y += row as f32 + row_gap;
        }
    }

    /// Края кнопки "Открыть папку" с левым краем `left`.
    fn open_button(&mut self, left: f32, scale: f32) -> (f32, f32) {
        let width = self.solid_width(scale, BUTTON, (Some(Icon::Folder), OPEN, Some(OPEN_KEY)));

        (left, left + width)
    }

    /// Рисует стартовый экран поверх пустого редактора: знак, кнопку "Открыть папку" и недавние
    /// проекты `recent` (путь и подпись); строка `picked` выбрана клавишами.
    /// В карте попаданий: кнопка "Открыть папку" - `WelcomeSpot::Open`, проекты -
    /// `WelcomeSpot::Recent` с номером в `recent` (`Item`), крестик у выбранного и под
    /// указателем проекта - `WelcomeSpot::Forget` (`Button`, подсказка "Убрать из недавних").
    pub fn welcome(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        recent: &[(PathBuf, String)],
        picked: usize,
    ) {
        let theme = self.theme;
        let Area { width, height, .. } = canvas.area;
        let (left, top) = origin(width, scale);
        // Знак: значок приложения 88.
        self.logo(canvas, size(LOGO, scale), (left, top), false);
        let name_left = left + (LOGO + 12.0) * scale;
        let name_top = top as i32 + (17.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Display,
            "PepeCode",
            (name_left, name_top),
            theme.text,
        );
        let version = &Phrase::Version(env!("CARGO_PKG_VERSION")).to_string();
        let version_top = top as i32 + (53.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Small,
            version,
            (name_left, version_top),
            theme.dim,
        );

        // Кнопка "Открыть папку": основная, клавиша-подсказка внутри.
        let (from, to) = self.open_button(left, scale);
        let solid = Solid {
            rect: Rect {
                left: from,
                top: (top + BUTTON_TOP * scale) as i32,
                width: to - from,
                height: size(BUTTON, scale),
            },
            kind: Fill::Primary,
            surface: theme.background,
            target: Target::Welcome(WelcomeSpot::Open),
            disabled: false,
            focus: picked == 0,
            sign: Some(Icon::Folder),
            label: OPEN,
            key: Some(OPEN_KEY),
        };
        self.solid(canvas, scale, solid);

        let fit = welcome_fit(height, scale);
        let recent = &recent[..recent.len().min(fit)];
        if recent.is_empty() {
            return;
        }
        let heading_top = (top + HEADING_TOP * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Title,
            t(Text::RecentProjects),
            (left, heading_top),
            theme.text,
        );
        let hint = Phrase::OpenBy(&self.keys.get(Act::ListAccept)).to_string();
        let hint = hint.as_str();
        let right = left + (COLUMN - 2.0 * SIDE) * scale;
        let hint_left = right - self.measure(Face::Caption, hint, scale);
        let hint_top = heading_top + (2.0 * scale) as i32;
        self.write(
            canvas,
            scale,
            Face::Caption,
            hint,
            (hint_left, hint_top),
            theme.dim,
        );
        let row = size(ROW, scale);
        let place = (
            left - 8.0 * scale,
            left - 8.0 * scale + (COLUMN - 32.0) * scale,
        );
        for (index, (path, label)) in recent.iter().enumerate() {
            let y = (top + ROWS_TOP * scale) as i32 + (index * row) as i32;
            let line = Rect {
                left: place.0,
                top: y,
                width: place.1 - place.0,
                height: row,
            };
            let mark = match picked == index + 1 {
                true => Mark::Picked,
                false => Mark::Plain,
            };
            let row = ListRow {
                hit: line,
                fill: line,
                target: Target::Welcome(WelcomeSpot::Recent(index)),
                role: Role::Item,
                mark,
                under: ListSurface::Ground,
            };
            let ink = self.list_row(canvas, scale, row);
            let forget = (
                Icon::X,
                Target::Welcome(WelcomeSpot::Forget(index)),
                FORGET_TIP,
            );
            let right = place.1 - 12.0 * scale;
            self.row_button(canvas, scale, (&row, ink.fill, right), forget);
            let name = path
                .file_name()
                .map_or_else(|| label.clone(), |name| name.to_string_lossy().into_owned());
            let room = place.1 - place.0 - (16.0 + ROW_BUTTON_ROOM) * scale;
            let name = self.fit(Face::Strong, &name, room, scale).into_owned();
            self.write(
                canvas,
                scale,
                Face::Strong,
                &name,
                (left, y + (7.0 * scale) as i32),
                theme.text,
            );
            let label = self.fit(Face::Small, label, room, scale).into_owned();
            let color = ink.faint;
            self.write(
                canvas,
                scale,
                Face::Small,
                &label,
                (left, y + (29.0 * scale) as i32),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_rows_are_found_where_they_are_drawn() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 1150,
            height: 600,
        };
        let (left, top) = origin(area.width, 1.0);
        // Высоты хватает на пять строк: шестой нет.
        assert_eq!(welcome_fit(600, 1.0), 5);
        assert_eq!(welcome_fit(100, 1.0), 0);
        let recent: Vec<(PathBuf, String)> = (0..7)
            .map(|index| (format!("/p/{index}").into(), format!("~/{index}")))
            .collect();
        let mut pixels = vec![0; 1150 * 600];
        let mut canvas = Canvas::new(&mut pixels, 1150, area);
        painter.welcome(&mut canvas, 1.0, &recent, 2);
        let at = |x: f32, y: f32| {
            let hit = painter.hits().at((f64::from(x), f64::from(y)));
            hit.map(|hit| hit.target)
        };
        assert_eq!(
            at(left + 10.0, top + BUTTON_TOP + 10.0),
            Some(Target::Welcome(WelcomeSpot::Open))
        );
        // Правее кнопки - мимо.
        assert_eq!(at(left + 600.0, top + BUTTON_TOP + 10.0), None);
        assert_eq!(
            at(left + 10.0, top + ROWS_TOP + 5.0),
            Some(Target::Welcome(WelcomeSpot::Recent(0)))
        );
        let second = top + ROWS_TOP + ROW + 5.0;
        assert_eq!(
            at(left + 300.0, second),
            Some(Target::Welcome(WelcomeSpot::Recent(1)))
        );
        assert_eq!(at(left + 10.0, top + ROWS_TOP + 5.0 * ROW + 5.0), None);
        // Выбрана вторая строка: её подложка есть, у первой - нет.
        let pixel = |row: usize| {
            pixels[(top + ROWS_TOP + ROW * row as f32 + 2.0) as usize * 1150 + left as usize]
        };
        assert_ne!(pixel(1), 0);
        assert_eq!(pixel(0), 0);
    }

    #[test]
    fn empty_editor_is_painted_in_the_middle() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        };
        let mut pixels = vec![0; 800 * 600];
        painter.empty_editor(&mut Canvas::new(&mut pixels, 800, area), 1.0);
        let drawn = |rows: std::ops::Range<usize>| {
            pixels[rows.start * 800..rows.end * 800]
                .iter()
                .any(|&pixel| pixel != 0)
        };
        assert!(drawn(200..400));
        assert!(!drawn(0..100) && !drawn(500..600));
        // Каждый пункт - кнопка с рукой, ниже предыдущего.
        let places: Vec<Rect> = (EMPTY_KEYS.iter())
            .map(|&(item, _, _)| {
                let hit = painter.hits().find(Target::Empty(item)).expect("пункт");
                assert_eq!(hit.role, Role::Button);
                hit.rect
            })
            .collect();
        assert!((places.windows(2)).all(|pair| pair[0].top + pair[0].height as i32 <= pair[1].top));
        let middle = (
            f64::from(places[1].left) + 5.0,
            f64::from(places[1].top) + 5.0,
        );
        let hit = painter.hits().at(middle).map(|hit| hit.target);
        assert_eq!(hit, Some(Target::Empty(EmptyItem::Grep)));
    }

    #[test]
    fn empty_editor_keys_come_from_the_keymap() {
        use crate::keys::{KeyName, Labels, Mods, Stroke};

        let mut painter = Painter::new();
        let ctrl_p = Stroke::new(Mods::CTRL, KeyName::Letter(b'P'));
        painter.set_keys(Labels::new([(Act::FindFile, ctrl_p)]));
        let area = Area {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        };
        let mut pixels = vec![0; 800 * 600];
        painter.begin();
        painter.empty_editor(&mut Canvas::new(&mut pixels, 800, area), 1.0);
        let list = crate::draw::base::drawn::list();
        let file = painter
            .hits()
            .find(Target::Empty(EmptyItem::File))
            .unwrap()
            .rect;
        let key = crate::draw::base::drawn::text(&list, "Ctrl+P").expect("сочетание из раскладки");
        let bottom = |rect: Rect| (rect.top + rect.height as i32) as f32;
        assert!(key.place.top >= file.top as f32 && key.place.bottom <= bottom(file));
        // У поиска по проекту сочетания нет: в его строке только подпись.
        let grep = painter
            .hits()
            .find(Target::Empty(EmptyItem::Grep))
            .unwrap()
            .rect;
        let texts = list.iter().filter(|drawn| {
            matches!(drawn.kind, crate::draw::base::drawn::Kind::Text { .. })
                && drawn.place.top >= grep.top as f32
                && drawn.place.bottom <= bottom(grep)
        });
        assert_eq!(texts.count(), 1);
        // Фраза с действием без сочетания - без клавиши.
        assert_eq!(Phrase::OpenBy(&"Enter").to_string(), "Enter - открыть");
        assert_eq!(Phrase::OpenBy(&"").to_string(), "открыть");
        assert!(!Phrase::WrapNote(&"").to_string().contains('·'));
        let save = Phrase::SaveBeforeProject(&"").to_string();
        assert_eq!(
            save,
            "есть несохранённые файлы: сохраните их перед сменой проекта"
        );
    }
}
