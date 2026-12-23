//! Меню вкладки и закрытие вкладок по его пунктам.

use std::path::{Path, PathBuf};

use pepe_lib::editor::tabs::{PathForm, TabAction, TabsToClose};
use pepe_ui::text::Phrase;

use super::{Panes, msg::PanesMsg};
use crate::{
    exec::{
        Cx,
        input::{Action, HitSpot},
        view::{OpenCause, Point, Project},
        work::RequestSlot,
    },
    popup::{
        Popup,
        msg::{Anchor, Item, MenuRequest, PopupRequest},
    },
    status::msg::StatusMsg,
    texts::msg::TextsMsg,
};

/// Слот вопроса, который задаёт меню вкладки.
const MENU: RequestSlot = RequestSlot::new("tab menu");

impl Panes {
    /// Закрывает вкладки, которые выбирает пункт `action` в меню вкладки `path`.
    pub(super) fn close(&self, path: &PathBuf, action: TabsToClose, cx: &mut Cx<Self>) {
        let paths =
            (self.state.get(&())).map_or_else(Vec::new, |it| it.tabs_to_close(path, action));
        if !paths.is_empty() {
            cx.send(TextsMsg::Close { paths });
        }
    }

    /// Копирует путь вкладки `path` в виде `form`.
    pub(super) fn copy_path(path: &Path, form: PathForm, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&()).map_or(Path::new(""), |root| root);
        let text = form.format(path, root);
        cx.send(StatusMsg::Done(Phrase::CopiedText(&text).to_string()));
        cx.copy(text);
    }

    /// Правая кнопка нажата на поле редактора в точке `at`. Фокус получает панель под этой точкой,
    /// и открывается меню её текста.
    pub(super) fn margin_menu(&mut self, at: Point, cx: &mut Cx<Self>) {
        self.focus_at(at, cx);
        if let Some(path) = self.shown() {
            cx.send(TextsMsg::Menu { path, at });
        }
    }

    pub(super) fn menu(&self, path: &PathBuf, (at, spot): (Point, HitSpot), cx: &mut Cx<Self>) {
        let (Some(opened), Some(state)) = (
            self.tabs.get(path).map(|tab| tab.opened),
            self.state.get(&()),
        ) else {
            return;
        };
        let Some((pane, _)) = state.find(path) else {
            return;
        };
        let actions = TabAction::menu(state.can_split(pane), &state.neighbour_sides(pane));
        let item = |action: &TabAction| {
            let (text, key) = action.label();

            Item {
                text: text.into(),
                key: Some(key),
                ..Item::default()
            }
        };
        let menu_request = MenuRequest {
            cause: Some(OpenCause {
                action: Action::Menu,
                spot,
            }),
            anchor: Anchor::Point(at),
            items: actions.iter().map(item).collect(),
            two_line_rows: false,
            locations_header: None,
        };
        cx.ask::<Popup>(PopupRequest::Menu(menu_request), MENU, move |answer| {
            let actions = actions.clone();

            PanesMsg::MenuAnswered {
                opened,
                actions,
                answer,
            }
        });
    }

    /// Выполняет пункт `action` меню вкладки `opened`, если она ещё открыта.
    pub(super) fn menu_answered(&mut self, opened: u64, action: TabAction, cx: &mut Cx<Self>) {
        let tab = self.tabs.iter().find(|(_, tab)| tab.opened == opened);
        let path = tab.map(|(path, _)| path.clone());
        let Some(path) = path else {
            return;
        };
        match action {
            TabAction::Split(side) => self.split(&path, side, cx),
            TabAction::Move(side) => {
                self.move_tab(cx, |state| state.try_move(&path, side));
            }
            TabAction::Path(form) => Self::copy_path(&path, form, cx),
            TabAction::Close | TabAction::Others | TabAction::Right | TabAction::All => {
                if let Some(action) = action.close() {
                    self.close(&path, action, cx);
                }
            }
        }
    }
}
