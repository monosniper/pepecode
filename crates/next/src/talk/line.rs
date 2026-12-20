//! Строка сообщения Claude: поле на месте строки статуса, его вид и что под указателем.

use pepe_ui::{
    draw::{Area, Display, FieldSpot, Look, pen::Pen},
    text::{Text, t},
};

use super::view::LINE;
use crate::{
    exec::{
        Reader, Seen, View,
        input::{Context, Cursor, K, Source, Under},
        view::{Area as AreaKey, AreaKind, AreaView, Keys, Place, PlaceView, Point},
    },
    status::view::STATUS,
    widget::{
        field::{self, Field},
        joined, measured,
    },
};

/// Отправить: Enter и его сочетания строки, удержание их не повторяет.
pub(super) const SEND: &[K] = &[K::ListAccept, K::ListOpenAside, K::FindSelectFound];
const OWN: &[K] = &[
    K::CommonCancel,
    K::ListAccept,
    K::ListOpenAside,
    K::FindSelectFound,
];
const ACTS: &[K] = &joined::<{ OWN.len() + field::ACTS.len() }>(&[OWN, field::ACTS]);

pub(super) struct Line {
    /// Которая это строка с начала работы: прочитанное из буфера - той, что просила.
    pub(super) number: u64,
    pub(super) field: Field,
}

impl View<AreaKey> for Line {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
                passing: false,
            }),
            take: true,
            acts: ACTS,
            once: SEND,
            ..AreaView::plain(AreaKind::Line {
                dismiss: false,
                keeps: true,
                high: false,
            })
        }
    }
}

impl View<Place> for Line {
    /// Строка статуса целиком.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let status = seen.place(&STATUS);

        status.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}

/// Место строки в окне.
fn area(seen: &Seen) -> Option<Area> {
    let rect = seen.place(&LINE)?.1.rect;

    Some(rect.area()).filter(|area| area.width > 0 && area.height > 0)
}

/// Поле в окне и угол строки.
pub(super) fn spot(seen: &Seen) -> Option<(FieldSpot, Area)> {
    let area = area(seen)?;
    let label = t(Text::ClaudeLabel);
    let spot = measured(seen.look(), seen.fonts(), |pen| {
        pen.status_field(area.width, label)
    });

    Some((spot, area))
}

impl Line {
    /// Над полем - курсор текста, нажатия считаются в символ; остальное нажатие клавиш не берёт.
    pub(super) fn under(&self, at: Point, seen: &Seen) -> Under {
        let Some((spot, area)) = spot(seen) else {
            return Under::default();
        };
        let x = at.x - area.left as f64;
        let y = (at.y - area.top as f64) as f32;
        let rect = spot.rect;
        let inside = (rect.left..rect.right()).contains(&(x as f32))
            && (rect.top as f32..rect.top as f32 + rect.height as f32).contains(&y);
        if !inside {
            return Under {
                still: true,
                ..Under::default()
            };
        }
        let by = (seen.fonts(), seen.look().scale);

        Under {
            source: Source::Text,
            cursor: Cursor::Text,
            spot: (
                0,
                pepe_ui::draw::pen::field_at(by, spot, self.field.input(), x),
            ),
            ..Under::default()
        }
    }

    pub(super) fn paint(&self, (look, seen): (&Look, &Seen), out: &mut Display) {
        let Some(area) = area(seen) else {
            return;
        };
        let lit = seen.hot(&LINE) == Some(Source::Text);
        let (label, input) = (t(Text::ClaudeLabel), self.field.input());
        out.part(area, |out| {
            let mut pen = Pen {
                out,
                look,
                fonts: seen.fonts(),
            };
            pen.status_prompt((area.width, area.height), label, input, lit);
        });
    }
}
