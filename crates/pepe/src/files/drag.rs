//! Перетаскивание строк дерева: что перетаскивают, папка броска, раскрытие свёрнутой под
//! указателем, автопрокрутка у края, подпись у указателя.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_lib::{
    editor::cursor_tracking::drag_speed,
    files::file_moves::{can_drop, drop_dir},
    infra::util::name,
    keymap::Gesture,
};
use pepe_ui::{
    draw::{
        DrawList, Face, TooltipLabel, UiStyle,
        hits::{HitTarget, HitZone},
        pen::row_height,
    },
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
    file_ops::msg::FileOpsMsg,
};

/// Сдвиг подписи от указателя при масштабе 1.
const LABEL_OFFSET: f64 = 12.0;

/// Сколько указатель стоит над свёрнутой папкой, пока она не раскроется.
const EXPAND_DELAY: Duration = Duration::from_millis(600);

/// Нажатые строки.
#[derive(Debug)]
pub(super) struct PressedRows {
    pub(super) row: usize,
    /// Нажатая - среди нескольких выделенных: одна она выбирается, если её не перетащили.
    pub(super) select_on_release: bool,
    pub(super) paths: Vec<PathBuf>,
    /// Свёрнутая папка под указателем и с какого времени.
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

    /// Когда папка под указателем раскроется.
    pub(super) fn expands_at(&self) -> Option<Instant> {
        self.hovered_folder
            .as_ref()
            .map(|(_, since)| *since + EXPAND_DELAY)
    }
}

/// Подпись перетаскиваемого у указателя.
pub(super) struct DragLabel {
    at: Point,
    /// Имя первого и сколько ещё.
    name: String,
    more: String,
}

impl ComputeView<Area> for DragLabel {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Floating)
    }
}

impl ComputeView<Place> for DragLabel {
    /// Левый верх; размер подписи - по её словам.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let shift = LABEL_OFFSET * f64::from(seen.look().scale.ui);

        Rect::new(self.at.x + shift, self.at.y + shift, 1.0, 1.0).into()
    }
}

impl DragLabel {
    pub(super) fn paint(&self, rect: Rect, look: &UiStyle, seen: &ViewReader, out: &mut DrawList) {
        let chip = TooltipLabel {
            face: Face::Body,
            text: &self.name,
            hint: &self.more,
        };
        let at = (rect.x as f32, (rect.y as f32).round() as i32);
        chip.paint(out, look, seen.fonts(), at);
    }
}

/// Скорость прокрутки дерева, в строках в секунду, пока перетаскиваемое держат в точке `at`: у
/// верхнего и нижнего края дерева, иначе ноль.
pub(super) fn autoscroll_speed(at: Point, seen: &ViewReader) -> f64 {
    let (Some((_, panel)), Some((_, tree))) = (seen.place(&PANEL), seen.place(&TREE)) else {
        return 0.0;
    };
    let (panel, tree) = (panel.rect, tree.rect);
    if !(panel.x..panel.x + panel.width).contains(&at.x) {
        return 0.0;
    }
    let row = row_height(seen.look().scale.ui) as f64;

    drag_speed(at.y - tree.y, row, tree.height - row, row)
}

impl Files {
    /// Перетаскиваемое - в точке `at`: папка броска - строки под ней, файла - его папка, остальной
    /// панели - корень. `pull` - сколько секунд указатель стоит у края: автопрокрутка дерева.
    pub(super) fn drag_to(&mut self, at: Point, pull: Option<f64>, cx: &mut Cx<Self>) {
        let panel = cx.views().place(&PANEL);
        let zone = match panel.is_some_and(|(_, place)| place.rect.contains(at)) {
            true => HitZone::Panel,
            false => HitZone::Pane,
        };
        // Строка - только под указателем над панелью: над текстом на той же высоте папки нет.
        let row = (zone == HitZone::Panel)
            .then(|| self.row_at(at, cx))
            .flatten();
        let copy = is_copy(cx);
        let (Some(shelf), Some(held)) = (self.tree.get_mut(&(), cx), &mut self.pressed_rows) else {
            return;
        };
        let target = row.map_or(HitTarget::Nothing, HitTarget::Row);
        let listed = self.panel.get(&()).is_some_and(|it| !it.lists.is_empty());
        let dir = drop_dir(&shelf.tree, target, zone).filter(|_| !listed);
        let dir = dir.filter(|dir| can_drop(&held.paths, dir, copy));
        let folded = row
            .and_then(|row| shelf.tree.nodes().get(row))
            .filter(|node| node.dir && !node.open && Some(&node.path) == dir.as_ref());
        held.hovered_folder = folded.map(|node| match held.hovered_folder.take() {
            Some((path, since)) if path == node.path => (path, since),
            _ => (node.path.clone(), cx.now),
        });
        shelf.drop_target = dir;
        if let Some(seconds) = pull {
            let page = cx
                .views()
                .place(&TREE)
                .map_or(0.0, |(_, place)| page(place.rect.height, cx.look()));
            let rows = shelf.rows(page);
            shelf
                .scroll
                .scroll_by(autoscroll_speed(at, &cx.views()) * seconds, rows, cx.now);
        }
        let more = match held.paths.len() {
            0 | 1 => String::new(),
            count => Phrase::AndMore(count - 1).to_string(),
        };
        let name = held
            .paths
            .first()
            .map_or_else(String::new, |path| name(path));
        self.drag_label.insert((), DragLabel { at, name, more }, cx);
    }

    /// Отпущено: перетаскиваемое ложится в папку под указателем, неперетащенная строка нажата.
    pub(super) fn finish_drag(&mut self, at: Point, moved: bool, cx: &mut Cx<Self>) {
        if moved {
            self.drag_to(at, None, cx);
        }
        let Some(held) = self.pressed_rows.take() else {
            return;
        };
        let dir = self.end_drag(cx);
        if moved {
            if let Some(dir) = dir {
                let (paths, copy) = (held.paths, is_copy(cx));
                cx.send(FileOpsMsg::Transfer { paths, dir, copy });
            }
            return;
        }
        if held.select_on_release {
            self.select(held.row, cx);
        }
        self.enter(held.row, cx);
    }

    /// Перетаскиваемого нет; итогом - папка, в которую оно легло бы.
    pub(super) fn end_drag(&mut self, cx: &mut Cx<Self>) -> Option<PathBuf> {
        self.pressed_rows = None;
        self.drag_label.remove(&(), cx);
        self.tree.get(&())?.drop_target.as_ref()?;

        self.tree.get_mut(&(), cx)?.drop_target.take()
    }

    /// Указатель простоял над свёрнутой папкой: она раскрывается.
    pub(super) fn expand_hovered(&mut self, cx: &mut Cx<Self>) {
        let held = self.pressed_rows.as_mut();
        let due = held.filter(|held| held.expands_at().is_some_and(|at| at <= cx.now));
        let Some((path, _)) = due.and_then(|held| held.hovered_folder.take()) else {
            return;
        };
        if let Some(row) = self.tree.get(&()).and_then(|shelf| shelf.row_of(&path)) {
            self.toggle(row, cx);
        }
    }
}

/// Перетаскивают копию: зажат Ctrl.
fn is_copy(cx: &Cx<Files>) -> bool {
    cx.read::<HeldModifiers>(&())
        .is_some_and(|mods| Gesture::TreeCopy.is_held(*mods))
}
