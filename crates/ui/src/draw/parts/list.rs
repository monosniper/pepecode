//! Части списков: подложка, значок, подпись и кнопка строки, строка кода, надпись пустого списка,
//! подвал и расчёт видимых строк.

use std::sync::Arc;

use super::{GhostButton, Painter, modal::wrap};
use crate::{
    draw::{FILL_HOVER, Face, Icon, Line, LineColors, Rect, Size, canvas::blend, code::rows_from},
    keys::KeyAction,
    syntax::Span,
    text::UiText,
    util::byte,
};

#[derive(Clone, Copy)]
pub struct RowBackground {
    pub rect: Rect,
    pub mark: RowState,
    /// Под указателем.
    pub hovered: bool,
    pub surface: Surface,
}

/// Цвета строки на её подложке: второстепенный текст и сама подложка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowColors {
    pub faint: u32,
    pub fill: u32,
}

impl Painter<'_> {
    fn surface_color(&self, surface: Surface) -> u32 {
        let theme = &self.style.theme;
        match surface {
            Surface::Raised => theme.raised,
            Surface::Chrome => theme.chrome,
            Surface::Background => theme.background,
            Surface::Inset => theme.inset,
        }
    }

    /// Рисует подложку строки, если она выбрана, показана или под указателем. Возвращает цвета для
    /// содержимого строки.
    pub fn row(&mut self, row: RowBackground) -> RowColors {
        let theme = &self.style.theme;
        let surface_color = self.surface_color(row.surface);
        let fill = match (row.mark, row.surface) {
            (RowState::Selected | RowState::Drop, Surface::Chrome) => Some(theme.picked),
            (RowState::Selected | RowState::Drop, _) => {
                Some(blend(surface_color, theme.accent, SELECTED_ALPHA))
            }
            (RowState::Shown, Surface::Chrome) => Some(theme.shown),
            (RowState::Shown, _) => Some(blend(surface_color, theme.text, FILL_HOVER)),
            _ if row.hovered => Some(blend(surface_color, theme.text, FILL_HOVER)),
            _ => None,
        };
        let rect = row.rect;
        if let Some(fill) = fill {
            let radius = match rect.height as f32 > self.scaled(TALL) {
                true => self.scaled(TALL_RADIUS),
                false => self.scaled(RADIUS),
            };
            let (edges, rows) = ((rect.left, rect.right()), (rect.top, rect.height));
            match row.mark {
                RowState::Drop => {
                    let border = self.style.scale.size(1.0) as f32;
                    self.bordered_rect(edges, rows, (radius, border), (theme.accent, fill));
                }
                _ => self.out.round(edges, rows, radius, fill),
            }
        }
        let faint = match row.mark {
            RowState::Selected => theme.muted,
            _ => theme.dim,
        };

        RowColors {
            faint,
            fill: fill.unwrap_or(surface_color),
        }
    }

    /// Рисует значок в начале строки с верхом `top`. Возвращает левый край подписи за ним.
    pub fn row_icon(&mut self, icon: Icon, (x, top, height): (f32, i32, usize), color: u32) -> f32 {
        let left = x + (self.scaled(ICON_WIDTH) - self.style.scale.icon(Size::S16)) / 2.0;
        self.icon(icon, Size::S16, (left, top, height), color);

        x + self.scaled(ROW_ICON_ROOM)
    }

    /// Рисует подпись, прижатую к правому краю `right` строки. Возвращает её левый край.
    pub fn row_aside(
        &mut self,
        (face, text): (Face, &str),
        (right, top, height): (f32, i32, usize),
        color: u32,
    ) -> f32 {
        if text.is_empty() {
            return right;
        }
        let left = right - self.width(face, text);
        let at = (left, self.style.scale.centered(face, top, height));
        self.write(face, text, at, color);

        left
    }

    /// Место кнопки у правого края `right` строки `row`.
    pub fn row_button_at(&self, row: Rect, right: f32) -> Rect {
        let button_side = self.scaled(ROW_BUTTON);

        Rect {
            left: right - button_side,
            top: row.top + (row.height as i32 - button_side as i32) / 2,
            width: button_side,
            height: button_side as usize,
        }
    }

    /// Рисует кнопку-значок строки на подложке цвета `fill`.
    pub fn row_button(&mut self, icon: Icon, rect: Rect, (fill, hovered): (u32, bool)) {
        let ghost = GhostButton {
            rect,
            radius: RADIUS,
            surface: fill,
            hovered,
            is_on: false,
            disabled: false,
        };
        self.icon_button((icon, self.style.theme.dim), ghost);
    }

    /// Рисует надпись пустого списка посередине между краями `edges` в строке с верхом `top` и
    /// высотой `height`; длинная продолжается ниже.
    pub fn list_empty(&mut self, (edges, top, height): ((f32, f32), i32, usize), text: &str) {
        let (scale, room) = (self.style.scale, edges.1 - edges.0);
        let mut top = scale.centered(Face::Body, top, height);
        for line in wrap((self.style, self.fonts, Face::Body), text, room, 0.0) {
            let line = self.fonts.fit(Face::Body, line.trim_end(), room, scale);
            let left = edges.0 + ((room - line.width()) / 2.0).max(0.0);
            self.out.text(&line, (left, top), self.style.theme.dim);
            top += scale.line(Face::Body) as i32;
        }
    }

    /// Рисует в полосе `edges` с верхом `top` и высотой `height` заголовок окошка и его сочетание;
    /// в узкой полосе укорачивается заголовок, а сочетанию бывает не место.
    pub(super) fn window_title(
        &mut self,
        (face, title, action): (Face, &str, KeyAction),
        (edges, top, height): ((f32, f32), i32, usize),
        gap: f32,
    ) {
        let scale = self.style.scale;
        let title = self.fonts.fit(face, title, edges.1 - edges.0, scale);
        let at = (edges.0, scale.centered(face, top, height));
        self.out.text(&title, at, self.style.theme.text);
        let key_left = edges.0 + title.width() + gap;
        if key_left + self.kbd_width(action) <= edges.1 {
            self.kbd(action, (key_left, top, height), None);
        }
    }

    /// Рисует подвал списка: сверху черта, слева клавиши с подписями, справа `note`.
    pub fn list_foot(&mut self, rect: Rect, keys: &[(KeyAction, &str)], note: &str) {
        let note_right = rect.right() - self.scaled(FOOT_PAD);
        self.list_foot_before(rect, note_right, keys, note);
    }

    /// Ширина подсказки подвала вместе с промежутком за ней; без сочетания подсказки нет.
    pub(super) fn foot_key_width(&self, (key, text): (KeyAction, &str)) -> f32 {
        match self.kbd_width(key) {
            0.0 => 0.0,
            width => {
                width + self.scaled(4.0) + self.width(Face::Caption, text) + self.scaled(FOOT_GAP)
            }
        }
    }

    /// То же, что `list_foot`, но надпись кончается у `note_right`: дальше стоит кнопка. Если места
    /// мало, пропадают подсказки с конца.
    pub(super) fn list_foot_before(
        &mut self,
        rect: Rect,
        note_right: f32,
        keys: &[(KeyAction, &str)],
        note: &str,
    ) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let border_color = self.raised_hair();
        let edges = (rect.left, rect.right());
        self.out
            .fill(edges, rect.top, scale.size(1.0), border_color);
        let top = scale.centered(Face::Caption, rect.top, rect.height);
        let mut next_left = rect.left + self.scaled(FOOT_PAD);
        for &(key, text) in keys {
            let gap = self.scaled(FOOT_GAP);
            if next_left + self.foot_key_width((key, text)) - gap > note_right {
                break;
            }
            let key_width = self.kbd(key, (next_left, rect.top, rect.height), None);
            if key_width == 0.0 {
                continue;
            }
            next_left += key_width + self.scaled(4.0);
            next_left += self.write(Face::Caption, text, (next_left, top), theme.dim)
                + self.scaled(FOOT_GAP);
        }
        let note = self
            .fonts
            .fit(Face::Caption, note, note_right - next_left, scale);
        let note_top = scale.centered(Face::Caption, rect.top, rect.height);
        self.out
            .text(&note, (note_right - note.width(), note_top), theme.dim);
    }

    /// Раскладывает начало кода `text`, которое помещается в `max_width`: это не больше `max_chars`
    /// символов, а табы и широкие знаки занимают и больше ячейки. На обрезанном краю ставится
    /// многоточие. Возвращает строку и число символов в ней.
    pub(super) fn lay_within(
        &self,
        text: &str,
        (max_chars, max_width): (usize, f32),
    ) -> (Arc<Line>, usize) {
        let scale = self.style.scale;
        let is_cut = text.chars().nth(max_chars).is_some();
        let shown_text: String = text.chars().take(max_chars).collect();
        let line = self.fonts.lay(Face::Mono, &shown_text, scale);
        let len = shown_text.chars().count();
        if len == 0 || !is_cut && line.width() <= max_width + 0.5 {
            return (line, len);
        }
        let ellipsis_width = self.width(Face::Mono, "…");
        let mut kept_len = (len - usize::from(is_cut)).min(len);
        loop {
            let mut kept_text: String = text.chars().take(kept_len).collect();
            kept_text.push('…');
            let line = self.fonts.lay(Face::Mono, &kept_text, scale);
            if line.width() <= max_width + 0.5 || kept_len == 0 {
                return (line, kept_len + 1);
            }
            // Лишнее измеряется, поэтому хватает одного-двух шагов.
            let extra = (line.width() - max_width) / ellipsis_width.max(1.0);
            kept_len = kept_len.saturating_sub((extra / 2.0).ceil().max(1.0) as usize);
        }
    }

    /// Рисует строку кода не шире `max_width`. Участки подсветки заданы в байтах, найденное - в
    /// символах: оно стоит на подложке, и строка сдвигается так, чтобы его было видно. Возвращает
    /// занятую ширину.
    pub fn code_in_row(
        &mut self,
        (text, spans, match_range): (&str, &[Span], (usize, usize)),
        (x, top): (f32, i32),
        max_width: f32,
    ) -> f32 {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let cell = self.width(Face::Mono, "0").max(1.0);
        let max_chars = (max_width / cell).max(0.0) as usize;
        let hidden_len = hidden_prefix_len(match_range, max_chars);
        let rest = &text[byte(text, hidden_len)..];
        let (line, shown_len) = self.lay_within(rest, (max_chars, max_width));
        let (found_start, found_end) = (
            match_range.0.saturating_sub(hidden_len),
            match_range.1.saturating_sub(hidden_len).min(shown_len),
        );
        if found_end > found_start {
            let rows = (top, scale.line(Face::Mono));
            for (left, right) in line.char_ranges(found_start, found_end) {
                let edges = (x + left, x + right);
                self.out.round(edges, rows, self.scaled(2.0), theme.found);
            }
        }
        let tint = LineColors {
            spans: spans.into(),
            base: byte(text, hidden_len),
        };
        self.out.code(&line, (x, top), theme.text, Some(tint));

        line.width()
    }
}

/// Доля цвета `accent` поверх поверхности у выбранной строки (`snout-row`).
pub(crate) const SELECTED_ALPHA: u32 = 0x29;
/// Место под значок в начале строки и промежуток после него, при масштабе 1.
pub(crate) const ICON_WIDTH: f32 = 16.0;
pub(crate) const ICON_GAP: f32 = 8.0;
/// Место, которое значок занимает перед подписью строки.
pub(crate) const ROW_ICON_ROOM: f32 = ICON_WIDTH + ICON_GAP;
/// Строка выше `TALL` (при масштабе 1) получает скругление `TALL_RADIUS`, остальные - `RADIUS`.
pub(crate) const TALL: f32 = 32.0;
pub(crate) const RADIUS: f32 = 4.0;
pub(crate) const TALL_RADIUS: f32 = 6.0;
/// Кнопка строки при масштабе 1: сторона и место под неё вместе с промежутком до текста.
pub(crate) const ROW_BUTTON: f32 = 24.0;
pub const ROW_BUTTON_ROOM: f32 = 32.0;
/// Надпись пустого списка, если владелец не задал свою.
pub const EMPTY_LIST_TEXT: UiText = UiText::NothingFound;

/// Поверхность под списком: от неё считаются подложки строк.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    /// Окошко, меню (`raised`).
    Raised,
    /// Панель файлов на фоне окна: у выбранной и показанной строк свои цвета темы, `picked` и
    /// `shown`.
    Chrome,
    /// Фон окна: стартовый экран.
    Background,
    /// Вдавленная рамка: список флажков в окошке.
    Inset,
}

/// Состояние строки, от которого зависит её подложка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowState {
    Plain,
    /// Выбранная клавишами.
    Selected,
    /// Файл показанной вкладки, когда фокус не у дерева.
    Shown,
    /// Директория, в которую попадёт перетаскиваемое: подложка выбранной строки, обведённая цветом
    /// `accent`.
    Drop,
}

/// Видимые строки списка из `count` строк высотой `row`, если его полоса высотой `height`
/// прокручена до строки `top` (возможно, дробной). Каждая строка - её номер и верх от верха полосы.
pub fn visible_rows(
    top: f64,
    row: usize,
    height: usize,
    count: usize,
) -> impl Iterator<Item = (usize, i32)> {
    let (first, hidden_height) = rows_from(top, row.max(1));
    let visible_count = (height + hidden_height).div_ceil(row.max(1));
    let end = (first + visible_count).min(count);

    (first.min(end)..end)
        .map(move |index| (index, ((index - first) * row) as i32 - hidden_height as i32))
}

/// Подвал списка (`pc-list-foot`): высота, поля, промежуток между пунктами.
pub const LIST_FOOTER_HEIGHT: f32 = 28.0;
pub(crate) const FOOT_PAD: f32 = 12.0;
pub(crate) const FOOT_GAP: f32 = 12.0;

/// Сколько символов строки скрыть слева, чтобы найденное `match_range` вместе с десятком символов
/// после него поместилось в `max_chars` ячеек. Начало найденного не скрывается никогда.
pub(crate) fn hidden_prefix_len(match_range: (usize, usize), max_chars: usize) -> usize {
    // На месте последнего поместившегося символа может стоять многоточие.
    if match_range.1 < max_chars {
        return 0;
    }

    (match_range.1 + 10)
        .saturating_sub(max_chars)
        .min(match_range.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, Item};

    #[test]
    fn far_match_shifts_the_line_into_view() {
        assert_eq!(hidden_prefix_len((5, 10), 80), 0);
        assert_eq!(hidden_prefix_len((100, 110), 80), 40);
        // Последний символ найденного спрятало бы многоточие.
        assert_eq!(hidden_prefix_len((70, 80), 80), 10);
        // Найденное не помещается целиком, и видно его начало.
        assert_eq!(hidden_prefix_len((100, 300), 80), 100);
    }

    #[test]
    fn visible_rows_follow_the_fractional_top_and_stop_at_the_end() {
        let rows: Vec<_> = visible_rows(0.0, 10, 30, 100).collect();
        assert_eq!(rows, [(0, 0), (1, 10), (2, 20)]);
        // Список, прокрученный на полстроки, показывает снизу ещё одну строку.
        let rows: Vec<_> = visible_rows(1.5, 10, 30, 100).collect();
        assert_eq!(rows, [(1, -5), (2, 5), (3, 15), (4, 25)]);
        assert_eq!(visible_rows(98.0, 10, 30, 100).count(), 2);
        assert_eq!(visible_rows(0.0, 10, 30, 0).count(), 0);
    }

    fn with_painter<R>(check: impl FnOnce(&mut Painter) -> R) -> R {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());

        check(&mut Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        })
    }

    /// Края подложки найденного `found` в строке `text`, нарисованной не шире `max_width`.
    fn found_edges(text: &str, found: (usize, usize), max_width: f32) -> (Vec<(f32, f32)>, f32) {
        with_painter(|painter| {
            let width = painter.code_in_row((text, &[], found), (0.0, 0), max_width);
            let edges = painter.out.items().iter().filter_map(|item| match item {
                Item::Round { edges, .. } => Some(*edges),
                _ => None,
            });

            (edges.collect(), width)
        })
    }

    #[test]
    fn match_is_marked_where_wide_signs_and_tabs_put_it() {
        let cell = with_painter(|painter| painter.width(Face::Mono, "0"));
        let assert_near = |edges: &[(f32, f32)], from: f32, to: f32| {
            let [(left, right)] = edges else {
                panic!("{edges:?}");
            };
            assert!(
                (left - from * cell).abs() < 0.5 && (right - to * cell).abs() < 0.5,
                "{edges:?}"
            );
        };
        assert_near(&found_edges("ab foo", (3, 6), 1000.0).0, 3.0, 6.0);
        assert_near(&found_edges("界界foo", (2, 5), 1000.0).0, 4.0, 7.0);
        assert_near(&found_edges("a\tfoo", (2, 5), 1000.0).0, 4.0, 7.0);
    }

    #[test]
    fn wide_code_stays_within_its_row() {
        let cell = with_painter(|painter| painter.width(Face::Mono, "0"));
        let max_width = 20.0 * cell;
        for text in ["x".repeat(40), "界".repeat(15), "\tx".repeat(9)] {
            let (_, width) = found_edges(&text, (0, 0), max_width);
            assert!(width <= max_width + 1.0, "{text:?}: {width}");
            assert!(width > max_width - 5.0 * cell, "{text:?}: {width}");
        }
    }

    /// Показанная строка видна на любой поверхности.
    #[test]
    fn shown_row_stands_out_on_every_surface() {
        for surface in [Surface::Chrome, Surface::Inset, Surface::Raised] {
            with_painter(|painter| {
                painter.row(RowBackground {
                    rect: Rect {
                        left: 0.0,
                        top: 0,
                        width: 100.0,
                        height: 24,
                    },
                    mark: RowState::Shown,
                    hovered: false,
                    surface,
                });
                assert_eq!(painter.out.items().len(), 1, "{surface:?}");
            });
        }
    }

    /// Сводка не ложится на подсказки клавиш: в узком списке она обрезана.
    #[test]
    fn note_of_the_foot_does_not_cover_the_keys() {
        with_painter(|painter| {
            let mut style = DEFAULT_STYLE.clone();
            let enter =
                crate::keys::Shortcut::new(crate::keys::Mods::NONE, crate::keys::KeyName::Enter);
            style.keys = crate::keys::ShortcutLabels::new([(KeyAction::ListAccept, enter)]);
            let painter = &mut Painter {
                out: &mut *painter.out,
                style: &style,
                fonts: painter.fonts,
            };
            let rect = Rect {
                left: 0.0,
                top: 0,
                width: 220.0,
                height: 30,
            };
            let note = "1000 совпадений в 200 файлах, показаны не все";
            painter.list_foot(rect, &[(KeyAction::ListAccept, "открыть")], note);
            let texts: Vec<_> = (painter.out.items().iter())
                .filter_map(|item| match item {
                    Item::Text(row) => Some((row.at().0, row.line().width())),
                    _ => None,
                })
                .collect();
            assert_eq!(texts.len(), 3);
            for pair in texts.windows(2) {
                assert!(pair[0].0 + pair[0].1 <= pair[1].0 + 0.5, "{texts:?}");
            }
        });
    }
}
