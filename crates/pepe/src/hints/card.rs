//! Окошко подсказки о слове и замечания: собирает карточку, выбирает ей место и находит её ссылки.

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

/// Карточка шириной не больше области текста `text_rect` со строками подсказки `hover` и замечания
/// `problem`; второе значение - ошибка ли замечание.
pub(super) fn card(
    (hover, problem): (Option<&HoverView>, Option<&HoveredProblemView>),
    text_rect: Rect,
    (style, fonts): (&UiStyle, &Fonts),
) -> Option<(HoverCard, bool)> {
    let lines = hover
        .map(|hover| card_rows(&hover.lines))
        .unwrap_or_default();
    let problem_row = problem.map(|problem| (problem.text.as_str(), problem.is_error));
    let area = text_rect.area();
    let card = HoverCard::lay(
        &lines,
        problem_row,
        (area.width, area.height),
        (style.scale, fonts),
    )?;

    Some((card, problem.is_some_and(|problem| problem.is_error)))
}

/// Файл, у текста которого стоит окошко.
pub(super) fn card_path<'a>(
    hover: Option<&'a HoverView>,
    problem: Option<&'a HoveredProblemView>,
) -> Option<&'a PathBuf> {
    hover
        .map(|hover| &hover.path)
        .or(problem.map(|problem| &problem.path))
}

/// Показанная карточка, область её текста и ошибка ли замечание.
fn drawn_card(views: &ViewReader) -> Option<(HoverCard, Rect, bool)> {
    let (hover, problem) = (views.read::<Hover>(&()), views.read::<HoveredProblem>(&()));
    let (_, text_place) = views.place(&text_area(card_path(hover, problem)?.clone()))?;
    let (card, is_error) = card(
        (hover, problem),
        text_place.rect,
        (views.style(), views.fonts()),
    )?;

    Some((card, text_place.rect, is_error))
}

fn card_rows(lines: &[InfoLine]) -> Vec<InfoRow<'_>> {
    lines
        .iter()
        .map(|line| InfoRow {
            text: line.text.as_str(),
            colors: line.colors.as_slice(),
            code: line.code,
        })
        .collect()
}

/// Прямоугольник `rect`, заданный от угла `corner`, в координатах окна.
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
    /// Карточка стоит под словом, а если не помещается - над ним. С текстом она не прокручивается:
    /// прокрутка её убирает.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let (hover, problem) = (views.read::<Hover>(&()), views.read::<HoveredProblem>(&()));
        let point = match (hover, problem) {
            (Some(hover), _) => match text_position(&hover.path, hover.at, views) {
                Some(PositionOnScreen::Visible(point, _)) => point,
                _ => return PlaceView::default(),
            },
            (None, Some(problem)) => {
                let anchor = self.0.as_ref().filter(|(path, _)| *path == problem.path);
                match anchor.and_then(|(path, word_start)| text_position(path, *word_start, views))
                {
                    Some(PositionOnScreen::Visible(word_point, _)) => word_point,
                    _ => problem.at,
                }
            }
            (None, None) => return PlaceView::default(),
        };
        let Some(path) = card_path(hover, problem) else {
            return PlaceView::default();
        };
        let Some((_, text_place)) = views.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let text_rect = text_place.rect;
        let Some((card, _)) = card((hover, problem), text_rect, (views.style(), views.fonts()))
        else {
            return PlaceView::default();
        };
        let bounds = pepe_ui::draw::PixelRect {
            left: 0,
            top: 0,
            ..text_rect.area()
        };
        let rect = card.rect(
            (point.x - text_rect.x, point.y - text_rect.y),
            bounds,
            views.style(),
        );

        window_rect(rect, (text_rect.x, text_rect.y)).into()
    }
}

impl Hints {
    /// Прямоугольники ссылок карточки в окне и их адреса.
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
