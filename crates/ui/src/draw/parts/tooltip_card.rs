//! Подсказка-карточка: значок с заголовком, строки "название - значение" и пояснение под чертой.

use super::{
    Painter,
    runs::{Run, RunRows},
};
use crate::draw::{Face, FloatingShape, Icon, PixelRect, Rect, Size, overlays::anchor_by};

/// Размеры при масштабе 1: ширина, поля, промежутки между частями и между строками, колонка
/// названий и высоты рядов.
const WIDTH: f32 = 380.0;
const PAD: f32 = 12.0;
const PAD_TOP: f32 = 8.0;
const GAP: f32 = 8.0;
const LINE_GAP: f32 = 4.0;
const LABEL: f32 = 64.0;
const LABEL_GAP: f32 = 12.0;
const TITLE_ROW: f32 = 18.0;
const ROW: f32 = 16.0;
/// Промежуток между строкой, о которой карточка, и ею самой.
const OFFSET: f32 = 4.0;
const MARGIN: f32 = 8.0;

/// Содержимое карточки.
#[derive(Clone, Debug, PartialEq)]
pub struct TooltipCard {
    pub icon: Icon,
    /// Заголовок: слово и имя, набранное как код.
    pub title: (&'static str, String),
    /// Подпись у правого края заголовка.
    pub aside: &'static str,
    pub lines: Vec<CardLine>,
    /// Пояснение под чертой: куски и набран ли каждый как код. Пустое - его нет.
    pub note: Vec<(bool, &'static str)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardLine {
    pub label: &'static str,
    pub value: String,
    pub tone: CardTone,
}

/// Как показано значение.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardTone {
    /// Кодом.
    Code,
    /// Кодом, цветом изменения.
    Changed,
    /// Приглушённым текстом: самого значения нет.
    Absent,
}

struct Rows {
    title: RunRows,
    aside_width: f32,
    values: Vec<RunRows>,
    note: Option<RunRows>,
    size: (f32, usize),
}

impl TooltipCard {
    fn rows(&self, painter: &Painter, max_width: f32) -> Rows {
        let scale = painter.style.scale;
        let width = painter.scaled(WIDTH).min(max_width);
        let content_width = width - painter.scaled(2.0 * PAD);
        let aside_width = painter.width(Face::Caption, self.aside);
        let title_width =
            content_width - scale.icon(Size::S16) - aside_width - painter.scaled(2.0 * GAP);
        let (word, name) = &self.title;
        let word = format!("{word} ");
        let title_runs: [Run; 2] = [(Face::Body, &word), (Face::Mono, name)];
        let title = RunRows::new(painter, &title_runs, title_width.max(1.0));
        let value_width = content_width - painter.scaled(LABEL + LABEL_GAP);
        let value_rows = |line: &CardLine| {
            let face = match line.tone {
                CardTone::Absent => Face::Caption,
                CardTone::Code | CardTone::Changed => Face::Small,
            };

            RunRows::new(painter, &[(face, &line.value)], value_width.max(1.0))
        };
        let values: Vec<RunRows> = self.lines.iter().map(value_rows).collect();
        let note_runs: Vec<Run> = (self.note.iter())
            .map(|&(is_code, text)| (if is_code { Face::Mono } else { Face::Caption }, text))
            .collect();
        let note = (!note_runs.is_empty())
            .then(|| RunRows::new(painter, &note_runs, content_width.max(1.0)));
        let value_count: usize = values.iter().map(RunRows::count).sum();
        let mut height = scale.size(PAD_TOP) + scale.size(PAD);
        height += title.count() * scale.size(TITLE_ROW) + scale.size(GAP);
        height += value_count * scale.size(ROW);
        height += values.len().saturating_sub(1) * scale.size(LINE_GAP);
        if let Some(note) = &note {
            height += 2 * scale.size(GAP) + note.count() * scale.size(ROW);
        }

        Rows {
            title,
            aside_width,
            values,
            note,
            size: (width, height),
        }
    }

    /// Рисует карточку под местом `target` окна `window`, а если снизу не помещается - над ним.
    pub fn draw_below(&self, painter: &mut Painter, target: PixelRect, window: PixelRect) {
        let margin = painter.scaled(MARGIN);
        let rows = self.rows(painter, window.width as f32 - 2.0 * margin);
        let at = (target.left as f64, (target.top + target.height) as f64);
        let offset = painter.scaled(OFFSET) as i32;
        let rect = anchor_by(target.height, at, rows.size, window, (offset, margin));
        self.paint(painter, rect, &rows);
    }

    fn paint(&self, painter: &mut Painter, rect: Rect, rows: &Rows) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        painter.float(rect, FloatingShape::Popup);
        let left = rect.left + painter.scaled(PAD);
        let right = rect.right() - painter.scaled(PAD);
        let title_row = scale.size(TITLE_ROW);
        let mut top = rect.top + scale.size(PAD_TOP) as i32;
        let title_height = rows.title.count() * title_row;
        painter.icon(self.icon, Size::S16, (left, top, title_height), theme.muted);
        let title_left = left + scale.icon(Size::S16) + painter.scaled(GAP);
        let title_colors = (theme.text, theme.text);
        (rows.title).paint(painter, (title_left, top), (title_row, None), title_colors);
        let aside_at = (
            right - rows.aside_width,
            scale.centered(Face::Caption, top, title_height),
        );
        painter.write(Face::Caption, self.aside, aside_at, theme.dim);
        top += (title_height + scale.size(GAP)) as i32;
        let row_height = scale.size(ROW);
        let value_left = left + painter.scaled(LABEL + LABEL_GAP);
        for (index, (line, value)) in self.lines.iter().zip(&rows.values).enumerate() {
            if index > 0 {
                top += scale.size(LINE_GAP) as i32;
            }
            let label_at = (left, scale.centered(Face::Caption, top, row_height));
            painter.write(Face::Caption, line.label, label_at, theme.dim);
            let color = match line.tone {
                CardTone::Code => theme.text,
                CardTone::Changed => theme.modified,
                CardTone::Absent => theme.dim,
            };
            value.paint(
                painter,
                (value_left, top),
                (row_height, None),
                (color, color),
            );
            top += (value.count() * row_height) as i32;
        }
        if let Some(note) = &rows.note {
            top += scale.size(GAP) as i32;
            let hair = painter.raised_hair();
            painter.out.fill((left, right), top, scale.size(1.0), hair);
            top += scale.size(GAP) as i32;
            let colors = (theme.muted, theme.muted);
            note.paint(painter, (left, top), (row_height, None), colors);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    #[test]
    fn card_stays_in_the_window_with_all_its_text() {
        let fonts = Fonts::new();
        let card = TooltipCard {
            icon: Icon::LogoGit,
            title: ("Подмодуль", "frontend/js/salesbot_designer/builder".into()),
            aside: "не скачан",
            lines: vec![
                CardLine {
                    label: "Адрес",
                    value: "git@git.example.ru:frontend/salesbot-builder.git".into(),
                    tone: CardTone::Code,
                },
                CardLine {
                    label: "Текущий",
                    value: "нет".into(),
                    tone: CardTone::Absent,
                },
            ],
            note: vec![(false, "Не скачан: "), (true, "git submodule update")],
        };
        let window = |width, height| PixelRect {
            left: 0,
            top: 0,
            width,
            height,
        };
        for (width, height, target_top) in [(800, 600, 20), (260, 600, 20), (800, 300, 260)] {
            let mut out = DrawList::default();
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            let target = PixelRect {
                left: 100,
                top: target_top,
                width: 100,
                height: 24,
            };
            card.draw_below(painter, target, window(width, height));
            let texts = out.texts();
            for text in &texts {
                assert!(text.left >= 0.0 && text.left + text.width <= width as f32);
                assert!(text.top >= 0 && text.top < height as i32);
                let is_apart = text.top >= target_top as i32 + 24 || text.top < target_top as i32;
                assert!(is_apart, "{}", text.text);
            }
            let text: String = texts.iter().map(|it| it.text).collect();
            assert!(text.contains("не скачан") && text.contains("Адрес"));
        }
    }
}
