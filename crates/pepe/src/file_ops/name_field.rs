//! Состояние поля имени в строке дерева: имя нового файла или директории либо переименование. Виды поля
//! и что в нём под указателем.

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

/// Действия поля имени сверх действий любого поля ввода.
const EXTRA_ACTIONS: &[KeyAction] = &[KeyAction::CommonCancel, KeyAction::ListAccept];
const ACTIONS: &[KeyAction] =
    &concat_actions::<{ EXTRA_ACTIONS.len() + field::ACTS.len() }>(&[EXTRA_ACTIONS, field::ACTS]);

pub(super) struct NameFieldState {
    /// Номер поля: по нему итог работы и прочитанное из буфера обмена попадают в то поле, что их
    /// просило.
    pub(super) number: u64,
    /// Каталог, в котором создают новое, либо переименовываемый путь.
    pub(super) target: PathBuf,
    /// Создаётся директория; иначе путь переименовывают.
    pub(super) creates_folder: bool,
    pub(super) field: Field,
    pub(super) error: Option<String>,
}

impl NameFieldState {
    pub(super) fn create_folder(number: u64, parent: PathBuf) -> Self {
        NameFieldState {
            number,
            target: parent,
            creates_folder: true,
            field: Field::new(""),
            error: None,
        }
    }

    /// Поле с прежним именем, в котором выделено всё, кроме расширения.
    pub(super) fn rename(number: u64, path: PathBuf, is_dir: bool) -> Self {
        let file_name = path.file_name().unwrap_or_default();
        let name = file_name.to_string_lossy();
        let mut field = Field::new(name.clone());
        field.select(0, stem(&name, is_dir));

        NameFieldState {
            number,
            field,
            creates_folder: false,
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
            creates_folder: self.creates_folder,
            text: input.text.to_owned(),
            caret: input.caret,
            selection: input.selection,
            preedit: input.preedit,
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
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: true,
                keeps_focus: false,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<view::Place> for NameFieldState {
    /// Место поля вычисляет дерево: поле стоит в его строке.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let place = views.read::<NameFieldRect>(&()).copied().flatten();

        place.unwrap_or_default()
    }
}

impl FileOps {
    /// Вызывает `apply` с полем, точкой в нём и шрифтами, если поле видно.
    pub(super) fn with_field_at(
        &mut self,
        at: Point,
        cx: &mut crate::exec::Cx<Self>,
        apply: impl FnOnce(&mut Field, (f64, FieldLayout), (&Fonts, Scale)),
    ) {
        let (font_metrics, views) = ((cx.fonts(), cx.style().scale), cx.views());
        let layout = field_layout(cx.now, &views);
        if let Some((name_field, layout)) = self.name_field.get_mut(&(), cx).zip(layout) {
            apply(&mut name_field.field, (at.x, layout), font_metrics);
        }
    }

    /// Нажатия в один символ поля считаются подряд. Над шапкой и подвалом панели поля нет, даже
    /// если дерево прокручено так, что оно заходит под них.
    pub(super) fn name_hit_test(
        &self,
        at: Point,
        now: Instant,
        views: &ViewReader,
    ) -> Option<HitInfo> {
        let name_field = self.name_field.get(&())?;
        let (_, tree) = views.place(&crate::files::view::TREE)?;
        let layout = field_layout(now, views).filter(|_| tree.rect.contains(at))?;
        let font_metrics = (views.fonts(), views.style().scale);

        Some(HitInfo {
            cursor_icon: CursorIcon::Text,
            click_group: (
                0,
                char_at_x(font_metrics, layout, name_field.field.input(), at.x),
            ),
            ..HitInfo::default()
        })
    }
}

/// Раскладка поля в координатах окна.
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
