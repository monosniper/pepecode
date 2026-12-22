//! Окошко подсказки о слове и замечания: карточка, её место, ссылки.

use std::path::PathBuf;

use pepe_lib::hints::hover::InfoLine;
use pepe_ui::draw::{
    Fonts, UiStyle,
    hover_card::{HoverCard, InfoRow},
};

use super::{
    CARD_AREA, Hints, HoverCardAnchor,
    view::{Hover, HoverView},
};
use crate::{
    diag::view::{HoveredProblem, HoveredProblemView},
    exec::{
        ComputeView, TrackingReader, ViewReader,
        view::{Place, PlaceId, PlaceView, Rect},
    },
    panes::view::text_area,
    texts::view::{PositionOnScreen, text_position},
};

/// Карточка окошка в месте текста `room`: строки подсказки о слове `hover` и строка замечания
/// `fault`; ошибка ли замечание.
pub(super) fn card(
    (hover, fault): (Option<&HoverView>, Option<&HoveredProblemView>),
    room: Rect,
    (style, fonts): (&UiStyle, &Fonts),
) -> Option<(HoverCard, bool)> {
    let lines = hover.map(|hover| rows(&hover.lines)).unwrap_or_default();
    let said = fault.map(|fault| (fault.text.as_str(), fault.is_error));
    let card = HoverCard::lay(&lines, said, room.area().width, (style.scale, fonts))?;

    Some((card, fault.is_some_and(|fault| fault.is_error)))
}

/// Текст, у которого стоит окошко: подсказки о слове, без неё - замечания.
pub(super) fn card_path<'a>(
    hover: Option<&'a HoverView>,
    fault: Option<&'a HoveredProblemView>,
) -> Option<&'a PathBuf> {
    hover
        .map(|hover| &hover.path)
        .or(fault.map(|fault| &fault.path))
}

/// Окошко в нарисованном кадре: карточка, место текста и ошибка ли замечание.
fn drawn_card(views: &ViewReader) -> Option<(HoverCard, Rect, bool)> {
    let (hover, fault) = (views.read::<Hover>(&()), views.read::<HoveredProblem>(&()));
    let (_, room) = views.place(&text_area(card_path(hover, fault)?.clone()))?;
    let (card, error) = card((hover, fault), room.rect, (views.style(), views.fonts()))?;

    Some((card, room.rect, error))
}

/// Строки карточки.
fn rows(lines: &[InfoLine]) -> Vec<InfoRow<'_>> {
    lines
        .iter()
        .map(|line| InfoRow {
            text: line.text.as_str(),
            colors: line.colors.as_slice(),
            code: line.code,
        })
        .collect()
}

/// Прямоугольник в окне из места `rect` от угла `corner`.
pub(super) fn window_rect(rect: pepe_ui::draw::Rect, corner: (f64, f64)) -> Rect {
    let (x, y) = (f64::from(rect.left), f64::from(rect.top));

    Rect::new(
        corner.0 + x,
        corner.1 + y,
        rect.width.into(),
        rect.height as f64,
    )
}

impl ComputeView<Place> for HoverCardAnchor {
    /// Под словом, а не влезает - над ним. Прокрутка подсказку убирает: с текстом она не
    /// сдвигается.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let (hover, fault) = (views.read::<Hover>(&()), views.read::<HoveredProblem>(&()));
        let at = match (hover, fault) {
            (Some(hover), _) => match text_position(&hover.path, hover.at, views) {
                Some(PositionOnScreen::Visible(at, _)) => at,
                _ => return PlaceView::default(),
            },
            (None, Some(fault)) => {
                let word = self.0.as_ref().filter(|(path, _)| *path == fault.path);
                match word.and_then(|(path, at)| text_position(path, *at, views)) {
                    Some(PositionOnScreen::Visible(start, _)) => start,
                    _ => fault.at,
                }
            }
            (None, None) => return PlaceView::default(),
        };
        let Some(path) = card_path(hover, fault) else {
            return PlaceView::default();
        };
        let Some((_, room)) = views.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let room = room.rect;
        let Some((card, _)) = card((hover, fault), room, (views.style(), views.fonts())) else {
            return PlaceView::default();
        };
        let within = pepe_ui::draw::PixelRect {
            left: 0,
            top: 0,
            ..room.area()
        };
        let rect = card.rect((at.x - room.x, at.y - room.y), within, views.style());

        window_rect(rect, (room.x, room.y)).into()
    }
}

impl Hints {
    /// Ссылки карточки в окне и их адреса.
    pub(super) fn links(&self, views: &ViewReader) -> Vec<(pepe_ui::draw::Rect, String)> {
        let id = PlaceId {
            area: CARD_AREA,
            parent: CARD_AREA,
        };
        let (Some(_), Some(place)) = (self.card.get(&()), views.read::<Place>(&id)) else {
            return Vec::new();
        };
        let (style, fonts) = (views.style(), views.fonts());
        let card = drawn_card(views).map(|(card, ..)| card);
        let rect = pepe_ui::draw::Rect {
            left: place.rect.x as f32,
            top: place.rect.y as i32,
            width: place.rect.width as f32,
            height: place.rect.height as usize,
        };

        card.map_or(Vec::new(), |card| card.links(rect, style, fonts))
    }
}
