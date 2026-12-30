//! Меню вкладки, закрытие вкладок и объединение панелей по его пунктам.

use std::path::{Path, PathBuf};

use pepe_lib::{
    editor::tabs::{PathForm, TabAction, TabsToClose},
    files::untitled::is_untitled,
    viewers::markdown_page::is_own_page,
};
use pepe_ui::text::{Phrase, UiText, shown, t};

use super::{Panes, msg::PanesMsg, state::PanesState};
use crate::{
    diffs::msg::{DiffsMsg, HistoryOf, HistoryRequest},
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
    vcs::view::ComparedCommit,
};

/// Слот вопроса, который задаёт меню вкладки.
const MENU: RequestSlot = RequestSlot::new("tab menu");

impl Panes {
    /// Закрывает вкладки, которые выбирает пункт `action` в меню вкладки `path`. Если таких нет,
    /// говорит об этом в строке статуса.
    pub(super) fn close(&self, path: &PathBuf, action: TabsToClose, cx: &mut Cx<Self>) {
        let paths =
            (self.state.get(&())).map_or_else(Vec::new, |it| it.tabs_to_close(path, action));
        if !paths.is_empty() {
            cx.send(TextsMsg::Close { paths });
        } else if let Some(reason) = close_refusal(action) {
            cx.send(StatusMsg::Fail(t(reason).into()));
        }
    }

    /// Закрывает вкладки, считая от показанной в активной панели. Без вкладок пункт, который
    /// закрывает не одну её, говорит об этом в строке статуса.
    pub(super) fn close_from_shown(&self, action: TabsToClose, cx: &mut Cx<Self>) {
        match self.shown_path() {
            Some(path) => self.close(&path, action, cx),
            None if action == TabsToClose::This => {}
            None => cx.send(StatusMsg::Fail(t(UiText::NoTabsToClose).into())),
        }
    }

    /// Собирает вкладки всех панелей в активной. Если панель одна, говорит об этом в строке
    /// статуса.
    pub(super) fn merge(&mut self, cx: &mut Cx<Self>) {
        if !self.move_tab(cx, PanesState::try_merge) {
            cx.send(StatusMsg::Fail(t(UiText::NothingToMerge).into()));
        }
    }

    /// Копирует путь вкладки `path` в виде `form`.
    pub(super) fn copy_path(path: &Path, form: PathForm, cx: &mut Cx<Self>) {
        if is_untitled(path) {
            return cx.send(StatusMsg::Fail(t(UiText::TabHasNoFile).into()));
        }
        let root = cx.read::<Project>(&()).map_or(Path::new(""), |root| root);
        let text = form.format(path, root);
        cx.send(StatusMsg::Done(
            Phrase::CopiedText(shown(&text)).to_string(),
        ));
        cx.copy(text);
    }

    /// Правая кнопка нажата на поле редактора в точке `at`. Фокус получает панель под этой точкой,
    /// и открывается меню её текста.
    pub(super) fn margin_menu(&mut self, at: Point, cx: &mut Cx<Self>) {
        self.focus_at(at, cx);
        if let Some(path) = self.shown_path() {
            cx.send(TextsMsg::Menu { path, at });
        }
    }

    pub(super) fn menu(&self, path: &PathBuf, (at, spot): (Point, HitSpot), cx: &mut Cx<Self>) {
        let (Some(opening_id), Some(state)) = (
            self.tabs.get(path).map(|tab| tab.opening_id),
            self.state.get(&()),
        ) else {
            return;
        };
        let repository = cx.read::<ComparedCommit>(&());
        let has_history = !is_own_page(path)
            && repository.is_some_and(|repository| path.starts_with(&repository.toplevel));
        let actions = TabAction::all().filter(|action| {
            let has_subject = match action {
                TabAction::History => has_history,
                TabAction::Path(_) => !is_untitled(path),
                _ => true,
            };

            has_subject && state.is_in_menu(path, *action)
        });
        let actions: Vec<TabAction> = actions.collect();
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
                opening_id,
                actions,
                answer,
            }
        });
    }

    /// Выполняет пункт `action` меню вкладки `opening_id`, если она ещё открыта.
    pub(super) fn menu_answered(&mut self, opening_id: u64, action: TabAction, cx: &mut Cx<Self>) {
        let tab = self
            .tabs
            .iter()
            .find(|(_, tab)| tab.opening_id == opening_id);
        let path = tab.map(|(path, _)| path.clone());
        let Some(path) = path else {
            return;
        };
        match action {
            TabAction::Split(side) => self.split(&path, side, cx),
            TabAction::Move(side) => {
                self.move_tab(cx, |state| state.try_move(&path, side));
            }
            TabAction::Merge => self.merge(cx),
            TabAction::History => cx.send(DiffsMsg::ShowHistory(HistoryRequest {
                path: Some(path),
                of: HistoryOf::File,
            })),
            TabAction::Path(form) => Self::copy_path(&path, form, cx),
            TabAction::Close(action) => self.close(&path, action, cx),
        }
    }
}

/// Почему закрывать нечего, хотя вкладки есть; `None` - закрыть можно всегда.
fn close_refusal(action: TabsToClose) -> Option<UiText> {
    match action {
        TabsToClose::Others => Some(UiText::NoOtherTabs),
        TabsToClose::Right => Some(UiText::NoTabsToTheRight),
        TabsToClose::Pane => Some(UiText::NoPaneToClose),
        TabsToClose::This | TabsToClose::All | TabsToClose::AllPanes => None,
    }
}
