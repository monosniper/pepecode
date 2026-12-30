//! Перетаскивание строк дерева: что перетаскивают и в какую директорию, подпись у указателя, раскрытие
//! директории, над которой указатель стоит, прокрутка у края дерева.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_lib::{
    editor::caret_tracking::drag_speed,
    files::file_moves::{can_drop, drop_dir},
    infra::util::name,
    keymap::Gesture,
};
use pepe_ui::{
    draw::{DrawList, Face, TooltipLabel, UiStyle, parts::row_height},
    text::Phrase,
};

use super::{
    Files,
    tree::page,
    view::{PANEL, TREE},
};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        view::{Area, AreaKind, AreaView, HeldModifiers, Place, PlaceView, Point, Rect},
    },
    file_ops::{msg::FileOpsMsg, view::NameField},
};

/// Сдвиг подписи от указателя при масштабе 1.
const LABEL_OFFSET: f64 = 12.0;

/// Сколько указатель должен простоять над свёрнутой директорией, чтобы она раскрылась.
const EXPAND_DELAY: Duration = Duration::from_millis(600);

/// Строки, нажатые левой кнопкой: их можно перетащить.
#[derive(Debug)]
pub(super) struct PressedRows {
    pub(super) row: usize,
    /// Нажата одна из нескольких выделенных строк. Если её не перетащат, выбранной останется она
    /// одна.
    pub(super) select_on_release: bool,
    pub(super) paths: Vec<PathBuf>,
    /// Свёрнутая директория под указателем и когда он на неё пришёл.
    hovered_folder: Option<(PathBuf, Instant)>,
}

impl PressedRows {
    pub(super) fn new(row: usize, select_on_release: bool, paths: Vec<PathBuf>) -> Self {
        PressedRows {
            row,
            select_on_release,
            paths,
            hovered_folder: None,
        }
    }

    pub(super) fn expands_at(&self) -> Option<Instant> {
        self.hovered_folder
            .as_ref()
            .map(|(_, started_at)| *started_at + EXPAND_DELAY)
    }
}

/// Подпись у указателя: что перетаскивают.
pub(super) struct DragLabel {
    at: Point,
    /// Имя первого файла; в `rest_label` - сколько ещё.
    name: String,
    rest_label: String,
}

impl ComputeView<Area> for DragLabel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for DragLabel {
    /// Левый верхний угол подписи: размер зависит от текста и нужен только при рисовании.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let offset = LABEL_OFFSET * f64::from(views.style().scale.ui);

        Rect::new(self.at.x + offset, self.at.y + offset, 1.0, 1.0).into()
    }
}

impl DragLabel {
    pub(super) fn paint(
        &self,
        rect: Rect,
        style: &UiStyle,
        views: &ViewReader,
        out: &mut DrawList,
    ) {
        let label = TooltipLabel {
            face: Face::Body,
            text: &self.name,
            hint: &self.rest_label,
        };
        let at = (rect.x as f32, (rect.y as f32).round() as i32);
        let window = views.window_area();
        // Подпись едет за указателем и под нижний край окна.
        out.viewport(window, |out| {
            label.paint(out, (style, views.fonts()), at, window.width);
        });
    }
}

/// С какой скоростью, в строках в секунду, прокручивать дерево, пока строки держат в точке `at`. Не
/// ноль только у верхнего и нижнего края дерева.
pub(super) fn autoscroll_speed(at: Point, views: &ViewReader) -> f64 {
    let (Some((_, panel)), Some((_, tree))) = (views.place(&PANEL), views.place(&TREE)) else {
        return 0.0;
    };
    let (panel_rect, tree_rect) = (panel.rect, tree.rect);
    if !(panel_rect.x..panel_rect.x + panel_rect.width).contains(&at.x) {
        return 0.0;
    }
    let row_height = row_height(views.style().scale.ui) as f64;

    drag_speed(
        at.y - tree_rect.y,
        row_height,
        tree_rect.height - row_height,
        row_height,
    )
}

impl Files {
    /// Строки перетащены в точку `at`. Лягут они в директорию под указателем, над файлом - в его директорию,
    /// над остальной панелью - в корень. `seconds` - сколько секунд указатель стоит у края: на
    /// столько дерево прокручивается.
    pub(super) fn drag_to(&mut self, at: Point, edge_seconds: Option<f64>, cx: &mut Cx<Self>) {
        let panel = cx.views().place(&PANEL);
        let is_over_panel = panel.is_some_and(|(_, place)| place.rect.contains(at));
        // Строка ищется, только если указатель над панелью: правее неё, на той же высоте, директории
        // нет.
        let row = is_over_panel.then(|| self.row_at(at, cx)).flatten();
        let copy = is_copy(cx);
        let (Some(tree_state), Some(pressed_rows)) =
            (self.tree.get_mut(&(), cx), &mut self.pressed_rows)
        else {
            return;
        };
        let has_list = self.panel.get(&()).is_some_and(|it| !it.lists.is_empty());
        let dir = drop_dir(&tree_state.tree, row, is_over_panel).filter(|_| !has_list);
        let dir = dir.filter(|dir| can_drop(&pressed_rows.paths, dir, copy));
        let closed_folder = row
            .and_then(|row| tree_state.tree.nodes().get(row))
            .filter(|node| node.dir && !node.open && Some(&node.path) == dir.as_ref());
        pressed_rows.hovered_folder =
            closed_folder.map(|node| match pressed_rows.hovered_folder.take() {
                Some((path, started_at)) if path == node.path => (path, started_at),
                _ => (node.path.clone(), cx.now),
            });
        tree_state.drop_target = dir;
        if let Some(seconds) = edge_seconds {
            let page = cx
                .views()
                .place(&TREE)
                .map_or(0.0, |(_, place)| page(place.rect.height, cx.style()));
            let rows = tree_state.rows(page, cx.read::<NameField>(&()));
            tree_state
                .scroll
                .scroll_by(autoscroll_speed(at, &cx.views()) * seconds, rows, cx.now);
        }
        let rest_label = match pressed_rows.paths.len() {
            0 | 1 => String::new(),
            count => Phrase::AndMore(count - 1).to_string(),
        };
        let name = pressed_rows
            .paths
            .first()
            .map_or_else(String::new, |path| name(path));
        self.drag_label.insert(
            (),
            DragLabel {
                at,
                name,
                rest_label,
            },
            cx,
        );
    }

    /// Кнопка отпущена. Перетащенное ложится в директорию под указателем; если строку не тащили, это
    /// простое нажатие на неё.
    pub(super) fn finish_drag(&mut self, at: Point, was_dragged: bool, cx: &mut Cx<Self>) {
        if was_dragged {
            self.drag_to(at, None, cx);
        }
        let Some(pressed_rows) = self.pressed_rows.take() else {
            return;
        };
        let dir = self.end_drag(cx);
        if was_dragged {
            if let Some(dir) = dir {
                let (paths, copy) = (pressed_rows.paths, is_copy(cx));
                cx.send(FileOpsMsg::Transfer { paths, dir, copy });
            }
            return;
        }
        if pressed_rows.select_on_release {
            self.select(pressed_rows.row, cx);
        }
        self.activate_row(pressed_rows.row, cx);
    }

    /// Кончает перетаскивание и возвращает директорию, в которую легли бы строки.
    pub(super) fn end_drag(&mut self, cx: &mut Cx<Self>) -> Option<PathBuf> {
        self.pressed_rows = None;
        self.drag_label.remove(&(), cx);
        self.tree.get(&())?.drop_target.as_ref()?;

        self.tree.get_mut(&(), cx)?.drop_target.take()
    }

    /// Раскрывает свёрнутую директорию, над которой указатель простоял достаточно.
    pub(super) fn expand_hovered(&mut self, cx: &mut Cx<Self>) {
        let pressed_rows = self.pressed_rows.as_mut();
        let expanding = pressed_rows
            .filter(|pressed_rows| pressed_rows.expands_at().is_some_and(|at| at <= cx.now));
        let Some((path, _)) = expanding.and_then(|pressed_rows| pressed_rows.hovered_folder.take())
        else {
            return;
        };
        if let Some(row) = self
            .tree
            .get(&())
            .and_then(|tree_state| tree_state.row_of(&path))
        {
            self.toggle(row, cx);
        }
    }
}

/// Зажат ли Ctrl: перетаскивание копирует, а не переносит.
fn is_copy(cx: &Cx<Files>) -> bool {
    cx.read::<HeldModifiers>(&())
        .is_some_and(|modifiers| Gesture::TreeCopy.is_held(*modifiers))
}
