//! Поле имени в строке дерева: новое или переименование, отказ под ним.

use std::{path::PathBuf, time::Instant};

use pepe_lib::files::file_ops::stem;
use pepe_ui::draw::{
    FieldLayout, Fonts, Rect, Scale,
    parts::{char_at_x, tree_field_layout},
};

use super::{
    FileOps,
    view::{NAME, NameField, NameFieldView},
};
use crate::{
    exec::{
        ComputeView, TrackingReader, ViewReader,
        input::{Context, CursorIcon, HitInfo, KeyAction},
        view::{self, Area, AreaKind, AreaView, KeyHandling, PlaceView, Point},
    },
    files::view::NameFieldRect,
    widget::{
        concat_actions,
        field::{self, Field},
    },
};

/// Свои действия поля имени, кроме действий поля ввода.
const EXTRA_ACTIONS: &[KeyAction] = &[KeyAction::CommonCancel, KeyAction::ListAccept];
const ACTS: &[KeyAction] =
    &concat_actions::<{ EXTRA_ACTIONS.len() + field::ACTS.len() }>(&[EXTRA_ACTIONS, field::ACTS]);

pub(super) struct NameFieldState {
    /// Которое это поле с начала работы: итоги и прочитанное из буфера - тому, что просило.
    pub(super) number: u64,
    /// Каталог нового или переименовываемый путь.
    pub(super) target: PathBuf,
    pub(super) new_is_folder: Option<bool>,
    pub(super) field: Field,
    pub(super) error: Option<String>,
}

impl NameFieldState {
    pub(super) fn create(number: u64, base: PathBuf, folder: bool) -> Self {
        NameFieldState {
            number,
            target: base,
            new_is_folder: Some(folder),
            field: Field::new(""),
            error: None,
        }
    }

    /// Имя выделено без расширения.
    pub(super) fn rename(number: u64, path: PathBuf, dir: bool) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut field = Field::new(name.clone());
        field.select(0, stem(&name, dir));

        NameFieldState {
            number,
            field,
            new_is_folder: None,
            error: None,
            target: path,
        }
    }
}

impl ComputeView<NameField> for NameFieldState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> NameFieldView {
        let input = self.field.input();

        NameFieldView {
            target: self.target.clone(),
            new_is_folder: self.new_is_folder,
            text: self.field.text().to_owned(),
            caret: input.caret,
            selection: input.selection,
            error: self.error.clone(),
        }
    }
}

impl ComputeView<Area> for NameFieldState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: true,
                keeps_focus: false,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<view::Place> for NameFieldState {
    /// Строка поля - в дереве: где она, знает оно.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let place = views.read::<NameFieldRect>(&()).copied().flatten();

        place.unwrap_or_default()
    }
}

impl FileOps {
    /// Указатель в точке `at` - полю.
    pub(super) fn with_field_at(
        &mut self,
        at: Point,
        cx: &mut crate::exec::Cx<Self>,
        give: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let (by, views) = ((cx.fonts(), cx.style().scale), cx.views());
        let spot = field_layout(cx.now, &views);
        if let Some((name, spot)) = self.name_field.get_mut(&(), cx).zip(spot) {
            give(&mut name.field, (at.x, spot), by);
        }
    }

    /// Нажатия подряд считаются в одно место поля. Над шапкой и подвалом поля нет: дерево уехало.
    pub(super) fn under_name(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let name = self.name_field.get(&())?;
        let (_, tree) = views.place(&crate::files::view::TREE)?;
        let spot = field_layout(now, views).filter(|_| tree.rect.contains(at))?;
        let by = (views.fonts(), views.style().scale);

        Some(HitInfo {
            cursor_icon: CursorIcon::Text,
            click_group: (0, char_at_x(by, spot, name.field.input(), at.x)),
            ..HitInfo::default()
        })
    }
}

/// Место поля в окне.
fn field_layout(now: Instant, views: &ViewReader) -> Option<FieldLayout> {
    let place = views.place(&NAME)?.1.at(now);
    let rect = Rect {
        left: place.x as f32,
        top: place.y as i32,
        width: place.width as f32,
        height: place.height as usize,
    };

    Some(tree_field_layout(views.style().scale, rect))
}
