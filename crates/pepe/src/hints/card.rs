//! Окошко подсказки о слове и замечания: карточка, её место, ссылки.

use std::path::PathBuf;

use pepe_lib::hints::hover::InfoLine;
use pepe_ui::draw::{
    Fonts, Look,
    info::{Card, InfoRow},
};

use super::{
    Board, Hints, TIP,
    view::{Hover, HoverView},
};
use crate::{
    diag::view::{FaultView, HoveredProblem},
    exec::{
        ComputeView, TrackingReader, ViewReader,
        view::{Place, PlaceId, PlaceView, Rect},
    },
    panes::view::text_area,
    texts::view::{Beneath, beneath},
};

/// Карточка окошка в месте текста `room`: строки подсказки о слове `hover` и строка замечания
/// `fault`; ошибка ли замечание.
pub(super) fn card(
    (hover, fault): (Option<&HoverView>, Option<&FaultView>),
    room: Rect,
    (look, fonts): (&Look, &Fonts),
) -> Option<(Card, bool)> {
    let lines = hover.map(|hover| rows(&hover.lines)).unwrap_or_default();
    let said = fault.map(|fault| (fault.text.as_str(), fault.error));
    let card = Card::lay(&lines, said, room.area().width, (look.scale, fonts))?;

    Some((card, fault.is_some_and(|fault| fault.error)))
}

/// Текст, у которого стоит окошко: подсказки о слове, без неё - замечания.
pub(super) fn card_path<'a>(
    hover: Option<&'a HoverView>,
    fault: Option<&'a FaultView>,
) -> Option<&'a PathBuf> {
    hover
        .map(|hover| &hover.path)
        .or(fault.map(|fault| &fault.path))
}

/// Окошко в нарисованном кадре: карточка, место текста и ошибка ли замечание.
fn drawn_card(seen: &ViewReader) -> Option<(Card, Rect, bool)> {
    let (hover, fault) = (seen.read::<Hover>(&()), seen.read::<HoveredProblem>(&()));
    let (_, room) = seen.place(&text_area(card_path(hover, fault)?.clone()))?;
    let (card, error) = card((hover, fault), room.rect, (seen.look(), seen.fonts()))?;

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
pub(super) fn placed(rect: pepe_ui::draw::Rect, corner: (f64, f64)) -> Rect {
    let (x, y) = (f64::from(rect.left), f64::from(rect.top));

    Rect::new(
        corner.0 + x,
        corner.1 + y,
        rect.width.into(),
        rect.height as f64,
    )
}

impl ComputeView<Place> for Board {
    /// Под словом, а не влезает - над ним. Прокрутка подсказку снимает: с текстом она не едет.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let (hover, fault) = (seen.read::<Hover>(&()), seen.read::<HoveredProblem>(&()));
        let at = match (hover, fault) {
            (Some(hover), _) => match beneath(&hover.path, hover.at, seen) {
                Some(Beneath::Seen(at, _)) => at,
                _ => return PlaceView::default(),
            },
            (None, Some(fault)) => {
                let word = self.0.as_ref().filter(|(path, _)| *path == fault.path);
                match word.and_then(|(path, at)| beneath(path, *at, seen)) {
                    Some(Beneath::Seen(start, _)) => start,
                    _ => fault.at,
                }
            }
            (None, None) => return PlaceView::default(),
        };
        let Some(path) = card_path(hover, fault) else {
            return PlaceView::default();
        };
        let Some((_, room)) = seen.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let room = room.rect;
        let Some((card, _)) = card((hover, fault), room, (seen.look(), seen.fonts())) else {
            return PlaceView::default();
        };
        let within = pepe_ui::draw::Area {
            left: 0,
            top: 0,
            ..room.area()
        };
        let rect = card.rect((at.x - room.x, at.y - room.y), within, seen.look());

        placed(rect, (room.x, room.y)).into()
    }
}

impl Hints {
    /// Ссылки карточки в окне и их адреса.
    pub(super) fn links(&self, seen: &ViewReader) -> Vec<(pepe_ui::draw::Rect, String)> {
        let id = PlaceId {
            area: TIP,
            parent: TIP,
        };
        let (Some(_), Some(place)) = (self.card.get(&()), seen.read::<Place>(&id)) else {
            return Vec::new();
        };
        let (look, fonts) = (seen.look(), seen.fonts());
        let card = drawn_card(seen).map(|(card, ..)| card);
        let rect = pepe_ui::draw::Rect {
            left: place.rect.x as f32,
            top: place.rect.y as i32,
            width: place.rect.width as f32,
            height: place.rect.height as usize,
        };

        card.map_or(Vec::new(), |card| card.links(rect, look, fonts))
    }
}
