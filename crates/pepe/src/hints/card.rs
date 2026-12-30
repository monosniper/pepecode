//! Окошко подсказки о слове и замечания: собирает карточку, выбирает ей место и рисует её.

use pepe_lib::hints::hover::InfoLine;
use pepe_ui::draw::{
    DrawList, Fonts, UiStyle,
    hover_card::{HoverCard, InfoRow},
    parts::Painter,
};

use super::{
    Hints, HoverCardAnchor,
    view::{Hover, HoverView},
};
use crate::{
    diag::view::{HoveredProblem, HoveredProblemView},
    exec::{
        ComputeView, TrackingReader, ViewReader,
        view::{Place, PlaceView, Rect},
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

/// Карточка на своём месте; прямоугольники - в координатах окна.
pub(super) struct CardLayout {
    pub(super) card: HoverCard,
    pub(super) is_error: bool,
    pub(super) text_rect: Rect,
    /// Место карточки от угла области текста.
    pub(super) rect_in_text: pepe_ui::draw::Rect,
    /// Карточка вместе с зазором до слова: указатель проходит по нему, не закрывая подсказки.
    area: Rect,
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

impl HoverCardAnchor {
    /// Раскладывает карточку под словом, а если она не помещается - над ним. С текстом она не
    /// прокручивается: прокрутка её убирает.
    pub(super) fn layout(&self, views: &mut TrackingReader) -> Option<CardLayout> {
        let (hover, problem) = (views.read::<Hover>(&()), views.read::<HoveredProblem>(&()));
        let point = match (hover, problem) {
            (Some(hover), _) => match text_position(&hover.path, hover.at, views) {
                Some(PositionOnScreen::Visible(point, _)) => point,
                _ => return None,
            },
            (None, problem) => {
                let problem = problem?;
                let anchor = self.0.as_ref().filter(|(path, _)| *path == problem.path);
                match anchor.and_then(|(path, word_start)| text_position(path, *word_start, views))
                {
                    Some(PositionOnScreen::Visible(word_point, _)) => word_point,
                    _ => problem.at,
                }
            }
        };
        let path = hover.map_or_else(|| problem.map(|it| &it.path), |hover| Some(&hover.path))?;
        let (_, text_place) = views.place(&text_area(path.clone()))?;
        let text_rect = text_place.rect;
        let (card, is_error) = card((hover, problem), text_rect, (views.style(), views.fonts()))?;
        let bounds = pepe_ui::draw::PixelRect {
            left: 0,
            top: 0,
            ..text_rect.area()
        };
        let word_bottom = point.y - text_rect.y;
        let rect_in_text = card.rect((point.x - text_rect.x, word_bottom), bounds, views.style());
        let line_height = views.style().line() as f64;
        let mut area = window_rect(rect_in_text, (text_rect.x, text_rect.y));
        let gap_below = area.y - point.y;
        let gap_above = point.y - line_height - (area.y + area.height);
        if gap_below > 0.0 {
            (area.y, area.height) = (point.y, area.height + gap_below);
        } else if gap_above > 0.0 {
            area.height += gap_above;
        }

        Some(CardLayout {
            card,
            is_error,
            text_rect,
            rect_in_text,
            area,
        })
    }
}

impl ComputeView<Place> for HoverCardAnchor {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let layout = self.layout(views);

        layout.map_or(PlaceView::default(), |layout| layout.area.into())
    }
}

impl Hints {
    /// Показанная карточка.
    pub(super) fn card_layout(&self, views: &ViewReader) -> Option<CardLayout> {
        let anchor = self.card.get(&())?;

        anchor.layout(&mut TrackingReader::untracked(*views))
    }

    /// Рисует карточку; имя под указателем, у которого есть объявление, подчёркнуто.
    pub(super) fn paint_card(&self, (style, views): (&UiStyle, &ViewReader), out: &mut DrawList) {
        let Some(layout) = self.card_layout(views) else {
            return;
        };
        let underlined = self.hovered_declaration(&layout, views);
        let fonts = views.fonts();
        let mut painter = Painter { out, style, fonts };
        painter.part(layout.text_rect.area(), |painter| {
            let CardLayout {
                card,
                is_error,
                rect_in_text,
                ..
            } = &layout;
            card.paint(painter, *rect_in_text, *is_error, underlined);
        });
    }
}
