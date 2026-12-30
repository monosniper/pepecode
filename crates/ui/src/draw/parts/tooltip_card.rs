//! Подсказка-карточка: значок с заголовком, строки "название - значение" и пояснение под чертой.

use super::{Painter, Run, button::narrowed};
use crate::draw::{
    Face, Fit, FloatingShape, Icon, Label, Paragraph, PixelRect, Rect, Size, overlays::anchor_by,
};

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

/// Содержимое карточки, разложенное в её ширину; место каждой надписи ставит `paint`.
struct Rows {
    title: Label,
    aside_width: f32,
    values: Vec<Label>,
    note: Option<Label>,
    size: (f32, usize),
}

impl TooltipCard {
    /// Раскладывает строки карточки не больше `max_size`: в низком окне последние строки теряют самые
    /// высокие части.
    fn rows(&self, painter: &Painter, (max_width, max_height): (f32, usize)) -> Rows {
        let scale = painter.style.scale;
        let width = painter.scaled(WIDTH).min(max_width);
        let content_width = width - painter.scaled(2.0 * PAD);
        let rows = |runs: &[Run], width: f32, (row_height, max_height): (f32, usize)| {
            let frame = Rect {
                left: 0.0,
                top: 0,
                width: width.max(1.0),
                height: max_height,
            };
            let paragraph = Paragraph::new(runs).with_row_height(scale.size(row_height));

            painter.fonts.paragraph(paragraph, frame, Fit::Wrap, scale)
        };
        // Имя важнее состояния: тому - не больше трети ряда.
        let aside_width = painter
            .width(Face::Caption, self.aside)
            .min(content_width / 3.0);
        let title_width =
            content_width - scale.icon(Size::S16) - aside_width - painter.scaled(2.0 * GAP);
        let (word, name) = &self.title;
        let word = format!("{word} ");
        let title_runs: [Run; 2] = [(Face::Body, &word), (Face::Mono, name)];
        let title = |max_height| rows(&title_runs, title_width, (TITLE_ROW, max_height));
        let value_width = content_width - painter.scaled(LABEL + LABEL_GAP);
        let value = |line: &CardLine, max_height| {
            let face = match line.tone {
                CardTone::Absent => Face::Caption,
                CardTone::Code | CardTone::Changed => Face::Small,
            };

            rows(&[(face, &line.value)], value_width, (ROW, max_height))
        };
        let note_runs: Vec<Run> = (self.note.iter())
            .map(|&(is_code, text)| (if is_code { Face::Mono } else { Face::Caption }, text))
            .collect();
        let note_label = |max_height| rows(&note_runs, content_width, (ROW, max_height));
        let has_note = !note_runs.is_empty();
        let mut gaps = scale.size(PAD_TOP) + scale.size(PAD) + scale.size(GAP);
        gaps += self.lines.len().saturating_sub(1) * scale.size(LINE_GAP);
        if has_note {
            gaps += 2 * scale.size(GAP);
        }
        let mut heights = vec![title(usize::MAX).height() as f32];
        let values = self.lines.iter().map(|line| value(line, usize::MAX));
        heights.extend(values.map(|label| label.height() as f32));
        if has_note {
            heights.push(note_label(usize::MAX).height() as f32);
        }
        let max_heights = narrowed(heights, max_height.saturating_sub(gaps) as f32);
        let max_heights: Vec<usize> = max_heights.iter().map(|height| *height as usize).collect();
        let title = title(max_heights[0]).in_own_height();
        let values = self.lines.iter().zip(&max_heights[1..]);
        let values: Vec<Label> = values
            .map(|(line, max_height)| value(line, *max_height).in_own_height())
            .collect();
        let note = max_heights.last().filter(|_| has_note);
        let note = note.map(|max_height| note_label(*max_height).in_own_height());
        let texts = values.iter().chain(&note).map(Label::height).sum::<usize>();

        Rows {
            size: (width, gaps + title.height() + texts),
            title,
            aside_width,
            values,
            note,
        }
    }

    /// Рисует карточку под местом `target` окна `window`, а если снизу не помещается - над ним.
    pub fn draw_below(&self, painter: &mut Painter, target: PixelRect, window: PixelRect) {
        let margin = painter.scaled(MARGIN);
        let max_size = (window.width as f32 - 2.0 * margin, window.height);
        let rows = self.rows(painter, max_size);
        let at = (target.left as f64, (target.top + target.height) as f64);
        let offset = painter.scaled(OFFSET) as i32;
        let rect = anchor_by(target.height, at, rows.size, window, (offset, margin));
        self.paint(painter, rect, rows);
    }

    fn paint(&self, painter: &mut Painter, rect: Rect, rows: Rows) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        painter.float(rect, FloatingShape::Popup);
        let left = rect.left + painter.scaled(PAD);
        let right = rect.right() - painter.scaled(PAD);
        let mut top = rect.top + scale.size(PAD_TOP) as i32;
        let title_height = rows.title.height();
        painter.icon(self.icon, Size::S16, (left, top, title_height), theme.muted);
        let title_left = left + scale.icon(Size::S16) + painter.scaled(GAP);
        let title = rows.title.moved_to((title_left, top));
        painter.out.text(&title, theme.text);
        let row = ((right - rows.aside_width, right), top, title_height);
        painter.write_row((Face::Caption, self.aside), row, Fit::CutEnd, theme.dim);
        top += (title_height + scale.size(GAP)) as i32;
        let row_height = scale.size(ROW);
        let value_left = left + painter.scaled(LABEL + LABEL_GAP);
        for (index, (line, value)) in self.lines.iter().zip(rows.values).enumerate() {
            if index > 0 {
                top += scale.size(LINE_GAP) as i32;
            }
            let label_edges = (left, value_left - painter.scaled(LABEL_GAP));
            let row = (label_edges, top, row_height);
            painter.write_row((Face::Caption, line.label), row, Fit::CutEnd, theme.dim);
            let color = match line.tone {
                CardTone::Code => theme.text,
                CardTone::Changed => theme.modified,
                CardTone::Absent => theme.dim,
            };
            let value = value.moved_to((value_left, top));
            painter.out.text(&value, color);
            top += value.height() as i32;
        }
        if let Some(note) = rows.note {
            top += scale.size(GAP) as i32;
            let hair = painter.raised_hair();
            painter.out.fill((left, right), top, scale.size(1.0), hair);
            top += scale.size(GAP) as i32;
            let note = note.moved_to((left, top));
            painter.out.text(&note, theme.muted);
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
