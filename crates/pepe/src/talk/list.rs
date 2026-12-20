//! Сохранённые чаты списком в панели файлов: первая реплика и стенограмма, свежие сверху.

use std::{path::PathBuf, time::Instant};

use pepe_ui::{
    draw::{
        Area, Display, Look,
        pen::{Pen, row_height},
    },
    text::Text as Words,
};

use crate::{
    exec::{
        Reader, Seen, View,
        input::{Context, K, Source, Under},
        view::{Area as AreaKey, AreaKind, AreaView, Keys, Point},
    },
    files::view::{Listing, ListingView, listing},
    widget::list::{List, Rows},
};

pub(super) const ACTS: &[K] = &[
    K::ListUp,
    K::ListDown,
    K::ListPageUp,
    K::ListPageDown,
    K::ListFirst,
    K::ListLast,
    K::ListAccept,
    K::ListOpenAside,
    K::CommonCancel,
];

/// Выбор строки удержанием не повторяется.
const ONCE: &[K] = &[K::ListAccept, K::ListOpenAside];

pub(super) struct Listed {
    /// Первая реплика и стенограмма.
    pub(super) rows: Vec<(String, PathBuf)>,
    pub(super) list: List,
}

impl View<Listing> for Listed {
    fn view(&self, (): &(), _: &mut Reader) -> ListingView {
        ListingView {
            label: Words::List,
            count: self.rows.len(),
        }
    }
}

impl View<AreaKey> for Listed {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Tree,
                text: false,
                passing: false,
            }),
            acts: ACTS,
            once: ONCE,
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

/// Место списка в окне.
pub(super) fn area(seen: &Seen) -> Option<Area> {
    let rect = seen.place(&listing(crate::exec::Part::Talk))?.1.rect;

    Some(rect.area()).filter(|area| area.width > 0 && area.height > 0)
}

impl Listed {
    /// Строки и сколько их видно в месте `area`.
    pub(super) fn shape(&self, area: Option<Area>, look: &Look) -> Rows<'static> {
        let height = area.map_or(0, |area| area.height);
        let page = (height as f64 / row_height(look.scale.ui) as f64).floor();

        Rows::Even {
            count: self.rows.len(),
            page: (page as usize).max(1),
        }
    }

    /// Строка под точкой окна.
    pub(super) fn row(&self, at: Point, now: Instant, seen: &Seen) -> Option<usize> {
        let area = area(seen)?;
        let y = at.y - area.top as f64;
        let size = (row_height(seen.look().scale.ui), area.height);

        self.list.under(y, size, self.rows.len(), now)
    }

    pub(super) fn under(&self, at: Point, now: Instant, seen: &Seen) -> Under {
        match self.row(at, now, seen) {
            Some(row) => Under {
                source: Source::Row(row),
                spot: (0, row),
                ..Under::default()
            },
            None => Under::default(),
        }
    }

    pub(super) fn paint(&self, now: Instant, (look, seen): (&Look, &Seen), out: &mut Display) {
        let Some(area) = area(seen) else {
            return;
        };
        let lit = match seen.hot(&listing(crate::exec::Part::Talk)) {
            Some(Source::Row(row)) => Some(row),
            _ => None,
        };
        let rows = self
            .rows
            .iter()
            .map(|(text, path)| (text.as_str(), path.as_path()));
        let top = self.list.drawn(now);
        out.part(area, |out| {
            let mut pen = Pen {
                out,
                look,
                fonts: seen.fonts(),
            };
            pen.files_list(area, rows, (self.list.picked(), lit), top);
        });
    }
}
