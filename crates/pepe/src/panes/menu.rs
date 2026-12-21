//! Меню вкладки и закрытие вкладок по его пунктам.

use std::path::{Path, PathBuf};

use pepe_lib::editor::tabs::{CloseAction, PathForm, TabAction};
use pepe_ui::text::Phrase;

use super::{Panes, msg::PanesMsg};
use crate::{
    exec::{
        Cx,
        input::{Action, InputSource},
        view::{EDITOR, Origin, Point, Project},
        work::RequestSlot,
    },
    layout::view::WindowLayout,
    popup::{
        Popup,
        msg::{Anchor, Item, MenuRequest, PopupRequest},
    },
    status::msg::StatusMsg,
    texts::msg::TextsMsg,
};

/// Место вопроса меню вкладки.
const MENU: RequestSlot = RequestSlot::new("tab menu");

impl Panes {
    /// Закрывает вкладки по пункту `action` вкладки `path`.
    pub(super) fn close(&self, path: &PathBuf, action: CloseAction, cx: &mut Cx<Self>) {
        let paths =
            (self.state.get(&())).map_or_else(Vec::new, |it| it.tabs_to_close(path, action));
        if !paths.is_empty() {
            cx.send(TextsMsg::Close { paths });
        }
    }

    /// Путь вкладки `path` в виде `form` - в буфер обмена.
    pub(super) fn copy_path(path: &Path, form: PathForm, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).map_or(Path::new(""), |root| root);
        let text = form.format(path, root);
        cx.send(StatusMsg::Done(Phrase::CopiedText(&text).to_string()));
        cx.copy(text);
    }

    /// Правая кнопка на поле редактора в точке `at`: клавиши - панели под ней, меню - её текста.
    pub(super) fn margin_menu(&mut self, at: Point, cx: &mut Cx<Self>) {
        let right = cx.read::<WindowLayout>(&()).is_some_and(|rooms| {
            let column = rooms.columns[1];

            column.width > 0 && at.x >= column.left as f64
        });
        self.switch_tab(cx, |sides| sides.select(right));
        cx.focus(EDITOR);
        if let Some(path) = self.shown() {
            cx.send(TextsMsg::Menu { path, at });
        }
    }

    pub(super) fn menu(
        &self,
        path: &PathBuf,
        right: bool,
        (at, source): (Point, InputSource),
        cx: &mut Cx<Self>,
    ) {
        let Some(opened) = self.tabs.get(path).map(|tab| tab.opened) else {
            return;
        };
        let item = |action: &TabAction| {
            let (text, key) = action.label(right);

            Item {
                text: text.into(),
                key: Some(key),
                ..Item::default()
            }
        };
        let act = Action::Menu;
        let listing = MenuRequest {
            origin: Some(Origin {
                action: act,
                source,
            }),
            anchor: Anchor::Point(at),
            items: TabAction::ALL.iter().map(item).collect(),
            two_line_rows: false,
            places: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(listing), MENU, move |answer| {
            PanesMsg::Picked { opened, answer }
        });
    }

    /// Выбран пункт меню вкладки `opened`, если она ещё открыта.
    pub(super) fn picked(&mut self, opened: u64, item: usize, cx: &mut Cx<Self>) {
        let tab = self.tabs.iter().find(|(_, tab)| tab.opened == opened);
        let path = tab.map(|(path, _)| path.clone());
        let Some((path, action)) = path.zip(TabAction::ALL.get(item)) else {
            return;
        };
        match *action {
            TabAction::MoveToOtherPane => self.move_to_pane(&path, None, cx),
            TabAction::Path(form) => Self::copy_path(&path, form, cx),
            TabAction::Close | TabAction::Others | TabAction::Right | TabAction::All => {
                if let Some(action) = action.close() {
                    self.close(&path, action, cx);
                }
            }
        }
    }
}
