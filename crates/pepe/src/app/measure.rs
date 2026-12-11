//! Мерка доставки: узкое окно в отрисовку - ширины, высота строки, подписи клавиш, карта
//! попаданий и нарисованное прошлого кадра (plan.md 3.11).

use pepe_ui::{
    keys::Act,
    paint::{self, Hits, MarkdownSpot, Painter},
};

pub(crate) struct Measure<'a>(pub(super) &'a mut Painter);

#[expect(dead_code, reason = "мерку читают Panes, Mouse, Viewers")]
impl Measure<'_> {
    /// Ширина подписи основным шрифтом интерфейса.
    pub(crate) fn width(&mut self, text: &str, scale: f32) -> f32 {
        self.0.text_width(text, scale)
    }

    pub(crate) fn line_height(&self, scale: f32) -> usize {
        paint::line_height(scale)
    }

    pub(crate) fn cell_width(&mut self, scale: f32) -> f32 {
        self.0.cell_width(scale)
    }

    pub(crate) fn key(&self, act: Act) -> String {
        self.0.key(act).to_owned()
    }

    pub(crate) fn hits(&self) -> &Hits {
        self.0.hits()
    }

    pub(crate) fn markdown_text(&self, a: MarkdownSpot, b: MarkdownSpot) -> String {
        self.0.markdown_text(a, b)
    }

    /// Место нарисованного Markdown в точке окна (`x`, `y`).
    pub(crate) fn markdown_spot(&mut self, x: f64, y: f64) -> Option<MarkdownSpot> {
        self.0.markdown_spot((x, y))
    }

    /// Слово нарисованного Markdown у места `spot`: начало и конец.
    pub(crate) fn markdown_word(&self, spot: MarkdownSpot) -> (MarkdownSpot, MarkdownSpot) {
        self.0.markdown_word(spot)
    }

    /// Абзац нарисованного Markdown у места `spot`: начало и конец.
    pub(crate) fn markdown_paragraph(&self, spot: MarkdownSpot) -> (MarkdownSpot, MarkdownSpot) {
        self.0.markdown_paragraph(spot)
    }

    /// Адрес нажимаемой ссылки кадра номер `index`.
    pub(crate) fn link(&self, index: usize) -> Option<String> {
        self.0.link(index).map(|link| link.url.clone())
    }
}
