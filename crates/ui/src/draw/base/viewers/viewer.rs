//! Общие части вкладок просмотра: полоса над просмотром (имя, сведения, кнопки), пилюля
//! сведений в углу и надпись посреди просмотра (нетекстовый файл, ход и ошибки загрузки).

use crate::draw::base::{
    Face, Painter,
    kit::{BADGE, BarButton, Canvas, Icon},
    size,
};

/// Высота полосы над просмотром (`size-head`).
pub(crate) const VIEW_BAR: f32 = 36.0;
/// Поля полосы слева и справа, промежуток между её пунктами.
pub(crate) const BAR_LEFT: f32 = 12.0;
pub(crate) const BAR_RIGHT: f32 = 6.0;
pub(crate) const BAR_GAP: f32 = 4.0;
/// Высота кнопки полосы (`pc-btn-sm`).
pub(crate) const BUTTON: f32 = 24.0;
/// Пилюля сведений: отступ от угла просмотра.
pub(crate) const PILL_AT: f32 = 12.0;
/// Надпись посреди просмотра: промежутки до заголовка и до пояснения.
pub(crate) const BADGE_GAP: f32 = 12.0;
pub(crate) const DETAIL_GAP: f32 = 4.0;

/// Полоса над просмотром: имя файла, сведения через точку, подпись справа и кнопки
/// (значок и подпись).
pub struct ViewBar<'a> {
    pub name: &'a str,
    pub details: &'a [&'a str],
    pub aside: &'a str,
    pub actions: &'a [(BarButton, Icon, &'a str)],
}

/// Надпись посреди просмотра: значок, ошибка ли это, заголовок и пояснение.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub sign: Icon,
    pub error: bool,
    pub title: String,
    pub detail: String,
}

impl Painter {
    /// Надпись `notice` посреди области `canvas`: значок на плашке, заголовок и пояснение.
    pub(crate) fn notice(&mut self, canvas: &mut Canvas, scale: f32, notice: &Notice) {
        let theme = self.theme;
        let (width, height) = (canvas.area.width as f32, canvas.area.height);
        let badge = size(BADGE, scale);
        let title = Face::Title.line(scale);
        let detail = Face::Caption.line(scale);
        let tall = badge
            + size(BADGE_GAP, scale)
            + title
            + match notice.detail.is_empty() {
                true => 0,
                false => size(DETAIL_GAP, scale) + detail,
            };
        let mut y = (height as i32 - tall as i32) / 2;
        let left = (width - badge as f32) / 2.0;
        let tint = if notice.error { theme.error } else { theme.dim };
        self.icon_badge(canvas, scale, (left, y), (notice.sign, tint));
        y += (badge + size(BADGE_GAP, scale)) as i32;
        let wide = self.measure(Face::Title, &notice.title, scale);
        let x = ((width - wide) / 2.0).max(0.0);
        self.write(
            canvas,
            scale,
            Face::Title,
            &notice.title,
            (x, y),
            theme.text,
        );
        if !notice.detail.is_empty() {
            y += (title + size(DETAIL_GAP, scale)) as i32;
            let wide = self.measure(Face::Caption, &notice.detail, scale);
            let x = ((width - wide) / 2.0).max(0.0);
            let color = theme.muted;
            self.write(canvas, scale, Face::Caption, &notice.detail, (x, y), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::base::Icon;

    #[test]
    fn icon_badge_is_a_square_of_hover_with_the_icon_in_the_middle() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let width = 60;
        let mut pixels = vec![0; width * 60];
        let canvas = &mut crate::draw::base::tests::whole(&mut pixels, width);
        painter.icon_badge(canvas, 1.0, (10.0, 10), (Icon::Archive, theme.error));
        assert_eq!(pixels[12 * width + 28], theme.hover);
        let inner = (18..38).flat_map(|y| (18..38).map(move |x| y * width + x));
        assert!(inner.into_iter().any(|at| pixels[at] != theme.hover));
        assert_eq!(pixels[50 * width + 28], 0);
    }
}
