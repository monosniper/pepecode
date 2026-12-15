//! Панели и вкладки: что показано и кто в редакторе принимает клавиши.

pub mod msg;
pub mod view;

use std::path::PathBuf;

use crate::{
    exec::{
        Component, Cx, Family, Part, Reader, Tracked, View, feeds,
        input::Input,
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, Place, ROOT, Rect},
    },
    texts::msg::TextsMsg,
};
use msg::PanesMsg;
use view::{Shown, ShownView};

/// Показанное в панелях и активная панель.
#[derive(Default)]
struct Sides {
    shown: [Option<PathBuf>; 2],
    right: bool,
}

/// Вкладка файла.
struct Tab {
    right: bool,
    /// Место в ряду.
    at: u64,
}

pub struct Panes {
    sides: Tracked<Sides>,
    tabs: Tracked<Tab>,
    next: u64,
}

/// Область текста файла `path`.
pub fn text_area(path: PathBuf) -> AreaRef {
    AreaRef::new(Part::Texts, AreaId::Text(path))
}

feeds! { Panes {
    sides: Sides[id: ()] => {
        Shown(id),
        Area(AreaRef { part: Part::Panes, area: AreaId::Editor }),
    }
    tabs: Tab[path: PathBuf] => {
        Place((Part::Panes, AreaRef { part: Part::Texts, area: AreaId::Text(path) })),
    }
} }

impl Sides {
    fn active(&self) -> Option<&PathBuf> {
        self.shown[usize::from(self.right)].as_ref()
    }
}

impl View<Shown> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> ShownView {
        ShownView {
            shown: self.shown.clone(),
            right: self.right,
        }
    }
}

impl View<Area> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            active: self.active().cloned().map(text_area),
            ..AreaView::plain(ROOT, AreaKind::Pane)
        }
    }
}

impl View<Place> for Tab {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> Rect {
        let area = seen
            .see::<Place>(&(Part::Layout, EDITOR))
            .copied()
            .unwrap_or_default();
        let Some(sides) = seen.see::<Shown>(&()) else {
            return Rect::default();
        };
        if sides.shown[usize::from(self.right)].as_ref() != Some(path) {
            return Rect::default();
        }
        let width = if sides.shown[1].is_some() {
            area.width / 2.0
        } else {
            area.width
        };
        let x = if self.right { area.x + width } else { area.x };

        Rect::new(x, area.y, width, area.height)
    }
}

impl Default for Panes {
    fn default() -> Self {
        Panes {
            sides: Tracked::starting([((), Sides::default())]),
            tabs: Tracked::default(),
            next: 0,
        }
    }
}

impl Panes {
    fn open(&mut self, path: PathBuf, right: bool, cx: &mut Cx<Self>) {
        let known = self.tabs.get(&path).map(|tab| tab.right);
        if known.is_none() {
            self.next += 1;
            self.tabs.insert(
                path.clone(),
                Tab {
                    right,
                    at: self.next,
                },
                cx,
            );
            cx.to(TextsMsg::Open(path.clone()));
        }
        self.show(path, known.unwrap_or(right), cx);
    }

    /// Показывает вкладку вместе с переходом клавиш в её панель.
    fn show(&mut self, path: PathBuf, right: bool, cx: &mut Cx<Self>) {
        if let Some(sides) = self.sides.get_mut(&(), cx) {
            sides.shown[usize::from(right)] = Some(path);
            sides.right = right;
        }
    }

    /// Вкладки панели по порядку.
    fn row(&self, right: bool) -> Vec<PathBuf> {
        let mut row: Vec<_> = self
            .tabs
            .iter()
            .filter(|(_, tab)| tab.right == right)
            .collect();
        row.sort_by_key(|(_, tab)| tab.at);

        row.into_iter().map(|(path, _)| path.clone()).collect()
    }

    fn close(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(tab) = self.tabs.get(path) else {
            return;
        };
        let right = tab.right;
        let row = self.row(right);
        let at = row.iter().position(|it| it == path).unwrap_or(0);
        let next = row
            .get(at + 1)
            .or_else(|| at.checked_sub(1).and_then(|at| row.get(at)));
        self.tabs.remove(path, cx);
        if let Some(sides) = self.sides.get_mut(&(), cx) {
            let shown = &mut sides.shown[usize::from(right)];
            if shown.as_ref() == Some(path) {
                *shown = next.cloned();
                sides.right &= sides.shown[1].is_some();
            }
        }
        cx.to(TextsMsg::Close(path.clone()));
    }
}

impl Component for Panes {
    const PART: Part = Part::Panes;
    const WATCHES: &'static [Family] = &[];
    type Msg = PanesMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: PanesMsg, cx: &mut Cx<Self>) {
        match msg {
            PanesMsg::Open { path, right } => self.open(path, right, cx),
            PanesMsg::Close(path) => self.close(&path, cx),
            PanesMsg::Side { right } => {
                if let Some(sides) = self.sides.get_mut(&(), cx) {
                    sides.right = right && sides.shown[1].is_some();
                }
            }
            PanesMsg::Next => {
                let Some(sides) = self.sides.get(&()) else {
                    return;
                };
                let (right, row) = (sides.right, self.row(sides.right));
                let at = row.iter().position(|path| Some(path) == sides.active());
                if let Some(path) = at.and_then(|at| row.get((at + 1) % row.len())) {
                    self.show(path.clone(), right, cx);
                }
            }
        }
    }

    fn input(&mut self, area: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let (
            AreaId::Editor,
            Input::Activate(AreaRef {
                area: AreaId::Text(path),
                ..
            }),
        ) = (area, input)
        else {
            return;
        };
        if let Some(tab) = self.tabs.get(&path) {
            self.show(path, tab.right, cx);
        }
    }

    /// Вкладки и показанное остаются.
    fn reset_after_panic(&mut self, _: &mut Cx<Self>) {}
}
