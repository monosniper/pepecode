//! Место окошка под кнопкой заголовка окна.

use pepe_ui::draw::{PixelRect, title::TitleBarLayout};

use crate::{
    exec::{
        ViewReader,
        view::{Project, Window},
    },
    layout::view::{HeadingTexts, WINDOW_BACKGROUND},
};

/// Где стоит окошко: область окна под заголовком и левый край кнопки.
#[derive(Clone, Copy)]
pub(super) struct TitleAnchor {
    pub(super) top: usize,
    pub(super) area: PixelRect,
    pub(super) left: f32,
}

/// Место под кнопкой заголовка с номером `button`.
pub(super) fn title_anchor(views: &ViewReader, button: usize) -> Option<TitleAnchor> {
    let window = views.read::<Window>(&())?;
    let (_, background) = views.place(&WINDOW_BACKGROUND)?;
    let top = background.rect.height as usize;
    views.read::<Project>(&())?;
    let texts = HeadingTexts::new(views);
    let (style, fonts) = (views.style(), views.fonts());
    let title_size = (background.rect.width as usize, style.scale.ui);
    let measure = &mut |face, text: &str| fonts.width(face, text, style.scale);
    let buttons = TitleBarLayout::button_edges(measure, title_size, texts.heading());
    let left = buttons[button].0;
    let area = PixelRect {
        left: 0,
        top: 0,
        width: window.width as usize,
        height: (window.height as usize).saturating_sub(top),
    };

    Some(TitleAnchor { top, area, left })
}
