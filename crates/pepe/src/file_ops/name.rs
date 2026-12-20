//! Поле имени в строке дерева: новое или переименование, отказ под ним.

use std::{path::PathBuf, time::Instant};

use pepe_lib::files::file_ops::stem;
use pepe_ui::draw::{
    FieldSpot, Fonts, Rect as Place, Scale,
    pen::{field_at, tree_field_at},
};

use super::{
    FileOps,
    view::{NAME, Naming, NamingView},
};
use crate::{
    exec::{
        Reader, Seen, View,
        input::{Context, Cursor, K, Under},
        view::{self, Area, AreaKind, AreaView, Keys, PlaceView, Point},
    },
    files::view::NamePlace,
    widget::{
        field::{self, Field},
        joined,
    },
};

/// Свои действия поля имени, кроме действий поля ввода.
const OWN: &[K] = &[K::CommonCancel, K::ListAccept];
const ACTS: &[K] = &joined::<{ OWN.len() + field::ACTS.len() }>(&[OWN, field::ACTS]);

pub(super) struct Name {
    /// Которое это поле с начала работы: итоги и прочитанное из буфера - тому, что просило.
    pub(super) number: u64,
    /// Каталог нового или переименовываемый путь.
    pub(super) target: PathBuf,
    pub(super) new: Option<bool>,
    pub(super) field: Field,
    pub(super) error: Option<String>,
}

impl Name {
    pub(super) fn create(number: u64, base: PathBuf, folder: bool) -> Self {
        Name {
            number,
            target: base,
            new: Some(folder),
            field: Field::new(""),
            error: None,
        }
    }

    /// Имя выделено без расширения.
    pub(super) fn rename(number: u64, path: PathBuf, dir: bool) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut field = Field::new(name.clone());
        field.select(0, stem(&name, dir));

        Name {
            number,
            field,
            new: None,
            error: None,
            target: path,
        }
    }
}

impl View<Naming> for Name {
    fn view(&self, (): &(), _: &mut Reader) -> NamingView {
        let input = self.field.input();

        NamingView {
            target: self.target.clone(),
            new: self.new,
            text: self.field.text().to_owned(),
            caret: input.caret,
            selection: input.selection,
            error: self.error.clone(),
        }
    }
}

impl View<Area> for Name {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            keys: Some(Keys {
                context: Context::Prompt,
                text: true,
                passing: false,
            }),
            take: true,
            acts: ACTS,
            ..AreaView::plain(AreaKind::Line {
                dismiss: true,
                keeps: false,
                high: false,
            })
        }
    }
}

impl View<view::Place> for Name {
    /// Строка поля - в дереве: где она, знает оно.
    fn view(&self, (): &(), seen: &mut Reader) -> PlaceView {
        let place = seen.see::<NamePlace>(&()).copied().flatten();

        place.unwrap_or_default()
    }
}

impl FileOps {
    /// Указатель в точке `at` - полю.
    pub(super) fn point(
        &mut self,
        at: Point,
        cx: &mut crate::exec::Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldSpot), (&Fonts, Scale)),
    ) {
        let (by, seen) = ((cx.fonts(), cx.look().scale), cx.seen());
        let spot = spot(cx.now, &seen);
        if let Some((name, spot)) = self.name.get_mut(&(), cx).zip(spot) {
            give(&mut name.field, (at.x, spot), by);
        }
    }

    /// Нажатия подряд считаются в одно место поля. Над шапкой и подвалом поля нет: дерево уехало.
    pub(super) fn under_name(&self, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
        let name = self.name.get(&())?;
        let (_, tree) = seen.place(&crate::files::view::TREE)?;
        let spot = spot(now, seen).filter(|_| tree.rect.has(at))?;
        let by = (seen.fonts(), seen.look().scale);

        Some(Under {
            cursor: Cursor::Text,
            spot: (0, field_at(by, spot, name.field.input(), at.x)),
            ..Under::default()
        })
    }
}

/// Место поля в окне.
fn spot(now: Instant, seen: &Seen) -> Option<FieldSpot> {
    let place = seen.place(&NAME)?.1.at(now);
    let rect = Place {
        left: place.x as f32,
        top: place.y as i32,
        width: place.width as f32,
        height: place.height as usize,
    };

    Some(tree_field_at(seen.look().scale, rect))
}
